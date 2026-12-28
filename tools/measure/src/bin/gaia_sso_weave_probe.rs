use std::collections::HashMap;
use std::sync::Arc;

use omegaflow::archivar::{BodyEphemeris, embedded_lsk, parse_exact_ephemeris};
use omegaflow::dastcom::{AsteroidRec, RECORD_STRIDE, parse_record};
use omegaflow::gaia_sso::{GaiaBody, parse_observation_csv};
use omegaflow::weberin::{GaiaFold, ReceiverWorldline, Weberin, frame_origin_name};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn usage() {
    println!(
        "usage: gaia_sso_weave_probe --receiver <name> --receiver-kind <body|reference-point> [--eph-dir <data-root>] [--dastcom <dastcom_asteroids.bin>] [--gaia <gaia_sso_tno.csv>]"
    );
}

fn read_recs(path: &str) -> Option<Vec<AsteroidRec>> {
    let bytes = std::fs::read(path).ok()?;
    Some(
        bytes
            .chunks_exact(RECORD_STRIDE)
            .filter_map(parse_record)
            .collect(),
    )
}

fn read_eph(dir: &str, name: &str) -> Option<BodyEphemeris> {
    let path = format!("{dir}/ssd.jpl.nasa.gov/ephemeris_{name}.slice");
    let bytes = std::fs::read(&path).ok()?;
    parse_exact_ephemeris(&bytes)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
        return;
    }
    let eph_dir = match arg_value(&args, "--eph-dir") {
        Some(d) => d,
        None => "data".to_string(),
    };
    let dastcom_path = match arg_value(&args, "--dastcom") {
        Some(d) => d,
        None => "sources/ssd.jpl.nasa.gov/dastcom_asteroids.bin".to_string(),
    };
    let gaia_path = match arg_value(&args, "--gaia") {
        Some(d) => d,
        None => "sources/gea.esac.esa.int/gaia_sso_tno.csv".to_string(),
    };
    let Some(receiver_name) = arg_value(&args, "--receiver") else {
        println!(
            "gaia_sso weave: no receiver worldline declared — the reduction is refused (pass --receiver <name> --receiver-kind <body|reference-point>)"
        );
        return;
    };
    let receiver = match arg_value(&args, "--receiver-kind").as_deref() {
        Some("body") => ReceiverWorldline::Body(&receiver_name),
        Some("reference-point") => ReceiverWorldline::ReferencePoint(&receiver_name),
        Some(other) => {
            println!(
                "gaia_sso weave: receiver kind `{other}` is not declared — pass body or reference-point"
            );
            return;
        }
        None => {
            println!(
                "gaia_sso weave: the receiver kind is undeclared — the reduction is refused (pass --receiver-kind <body|reference-point>)"
            );
            return;
        }
    };

    let recs = match read_recs(&dastcom_path) {
        Some(r) if !r.is_empty() => r,
        _ => {
            println!("gaia_sso weave: {dastcom_path} bin void — the MPC-Kepler line stays unread");
            return;
        }
    };
    let gaia_text = match std::fs::read_to_string(&gaia_path) {
        Ok(t) => t,
        Err(_) => {
            println!(
                "gaia_sso weave: {gaia_path} CSV void — run gaia_sso_compiler first; the Gaia line stays unread"
            );
            return;
        }
    };
    let Some(lsk) = embedded_lsk() else {
        println!(
            "gaia_sso weave: the embedded leap-second table is void — the transit epoch stays unread"
        );
        return;
    };
    let gaia_bodies: Vec<GaiaBody> = match parse_observation_csv(&gaia_text, &lsk) {
        Some((bodies, _)) => bodies,
        None => {
            println!("gaia_sso weave: {gaia_path} reads but does not parse to transit bodies");
            return;
        }
    };
    let mut eph: HashMap<String, BodyEphemeris> = HashMap::new();
    let mut sun_map: HashMap<String, BodyEphemeris> = HashMap::new();
    if matches!(receiver, ReceiverWorldline::Body(_)) {
        let Some(receiver_eph) = read_eph(&eph_dir, receiver.label()) else {
            println!(
                "gaia_sso weave: the {} ephemeris bin is void — the receiver worldline stays undeclared; the reduction is refused",
                receiver.label()
            );
            return;
        };
        eph.insert(receiver.label().to_string(), receiver_eph);
    }
    let Some(origin) = frame_origin_name() else {
        println!("gaia_sso weave: the frame-origin declaration is void — the fold stays unread");
        return;
    };
    let Some(sun) = read_eph(&eph_dir, &origin) else {
        println!(
            "gaia_sso weave: the sun ephemeris bin is void — the heliocentric fold stays unread"
        );
        return;
    };
    sun_map.insert(origin, sun);

    let mut w = Weberin::new();
    w.eph = Some(Arc::new(eph));
    w.sun = Some(Arc::new(sun_map));
    let verdicts = w.weave_gaia_line(receiver, &recs, &[], &gaia_bodies);
    if verdicts.is_empty() {
        println!("gaia_sso weave: no body carries both lines — the fold stays closed");
        return;
    }
    let transits_all: usize = gaia_bodies.iter().map(|b| b.transits.len()).sum();
    println!(
        "=== the second body line — MPC Kepler (dastcom elements) against the Gaia DR3 SSO measured astrometry (angular, no distance fabricated) ==="
    );
    let receiver_kind = match receiver {
        ReceiverWorldline::Body(_) => "body",
        ReceiverWorldline::ReferencePoint(_) => "reference-point",
    };
    println!(
        "=== receiver worldline: {} ({receiver_kind}, declared, echoed in every verdict) ===",
        receiver.label()
    );
    let mut placed = 0usize;
    let mut riss = 0usize;
    let mut absent = 0usize;
    let mut unjudgeable = 0usize;
    for v in &verdicts {
        match &v.fold {
            GaiaFold::Placed {
                total,
                within_sigma,
                median_sep_arcsec,
                median_sigma_arcsec,
                max_sep_arcsec,
            } => {
                placed += 1;
                println!(
                    "weberin-gaia {} placed angular transits {total} within-sigma {within_sigma} median-residual {median_sep_arcsec:.3} arcsec median-gaia-sigma {median_sigma_arcsec:.3} arcsec max-residual {max_sep_arcsec:.3} arcsec",
                    v.name
                );
            }
            GaiaFold::Riss {
                total,
                within_sigma,
                median_sep_arcsec,
                median_sigma_arcsec,
                max_sep_arcsec,
            } => {
                riss += 1;
                println!(
                    "weberin-gaia {} riss angular transits {total} within-sigma {within_sigma} median-residual {median_sep_arcsec:.3} arcsec median-gaia-sigma {median_sigma_arcsec:.3} arcsec max-residual {max_sep_arcsec:.3} arcsec knot mpc-keplerian+gaia-astrometry",
                    v.name
                );
            }
            GaiaFold::Absent { line } => {
                absent += 1;
                println!(
                    "weberin-gaia {} pending (nicht_gemessen) sep pending (nicht_gemessen) missing {line}",
                    v.name
                );
            }
            GaiaFold::Unjudgeable { transits } => {
                unjudgeable += 1;
                println!(
                    "weberin-gaia {} unjudgeable transits {transits} — the observer reference is void at the transit epochs",
                    v.name
                );
            }
        }
    }
    println!(
        "weberin-gaia tally: {placed} placed | {riss} riss | {absent} pending (nicht_gemessen) | {unjudgeable} unjudgeable | {transits_all} Gaia transits held"
    );
}
