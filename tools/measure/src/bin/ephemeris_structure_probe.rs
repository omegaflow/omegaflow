use omegaflow::archivar::{
    BodyEphemeris, J2000_EPOCH, exact_ephemeris_coverage_jd, parse_exact_ephemeris,
};

const DAY_S: f64 = 86400.0;

fn fmt_opt(v: Option<f64>) -> String {
    match v {
        Some(x) => format!("{x:.6}"),
        None => "-".to_string(),
    }
}

fn report(path: &str, eph: &BodyEphemeris, size: u64) {
    let Some((lo, hi)) = exact_ephemeris_coverage_jd(eph) else {
        println!("structure {path}: {size} B · exact ephemeris carries no span");
        return;
    };
    let years = (hi - lo) / 365.25;
    let props = match &eph.props {
        Some(p) => format!(
            "α0 {:.4} δ0 {:.4} w0 {:.4} radius {:.0} m flattening {} gm {} j2 {} j4 {} ω_g {}",
            p.alpha0_deg,
            p.delta0_deg,
            p.w0_deg,
            p.radius_m,
            fmt_opt(p.flattening),
            fmt_opt(p.gm),
            fmt_opt(p.j2),
            fmt_opt(p.j4),
            match p.omega_g {
                Some((v, s)) => format!("({v:.6},{s:.6})"),
                None => "-".to_string(),
            },
        ),
        None => "props pending (nicht_gemessen) (pending)".to_string(),
    };
    let (slices, target, orientation, sha) = match eph.exact.as_ref() {
        Some(exact) => (
            exact.slice_count(),
            exact.target(),
            if exact.orientation.is_some() {
                "raw PCK/BPC/FK"
            } else {
                "orientation pending (nicht_gemessen) (pending)"
            },
            exact.sha256.as_deref().unwrap_or("-"),
        ),
        None => (0, 0, "pending (nicht_gemessen)", "-"),
    };
    println!(
        "structure {path}: {size} B · {slices} exact slices target {target} · span jd [{lo:.3}..{hi:.3}] = {years:.0} yr · orientation {orientation} · sha256 {sha} · {props}",
    );
    let anchor = J2000_EPOCH + (1503273600.0 + 18.0 * 3600.0 + 26.0 * 60.0 + 40.0) / DAY_S;
    let covers_anchor = lo <= anchor && anchor <= hi;
    println!("  anchor 2017-08-21 jd {anchor:.3} covered: {covers_anchor}");
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!(
            "structure: paths pending (nicht_gemessen) — pass one or more ephemeris_*.slice or raw SPK paths"
        );
        return;
    }
    for path in &paths {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("structure {path}: reads void — {e}");
                continue;
            }
        };
        let size = bytes.len() as u64;
        let eph = match parse_exact_ephemeris(&bytes) {
            Some(e) => e,
            None => {
                eprintln!("structure {path}: {size} B carry no raw SPK/EPHS exact ephemeris");
                continue;
            }
        };
        report(path, &eph, size);
    }
}
