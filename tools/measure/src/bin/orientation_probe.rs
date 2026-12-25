use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use omegaflow::archivar::{
    BodyEphemeris, ExactKernelPaths, J2000_EPOCH, body_barycenter_position, body_fixed_to_icrs,
    body_orientation_angles, embedded_lsk, exact_ephemeris_coverage_jd, fetch_asset_bytes,
    icrs_to_body_surface, light_time_worldline, parse_exact_ephemeris_bytes_with,
};
use omegaflow::odp::{dsn_host, dsn_station};
use omegaflow::weberin::frame_origin_name;

const DAY_S: f64 = 86400.0;
const RAD_DEG: f64 = 180.0 / std::f64::consts::PI;
const EARTH_MEAN_RADIUS_M: f64 = 6371.0e3;
const SWEEP_SAMPLES: usize = 9;

const ANCHOR_UNIX: f64 = 1503273600.0 + 18.0 * 3600.0 + 26.0 * 60.0 + 40.0;

struct LineSpec {
    word: &'static str,
    netloc: &'static str,
    sun_asset: &'static str,
    earth_asset: &'static str,
    mars_asset: Option<&'static str>,
}

const LINES: [LineSpec; 5] = [
    LineSpec {
        word: "de441",
        netloc: "ssd.jpl.nasa.gov",
        sun_asset: "ephemeris_sun.slice",
        earth_asset: "ephemeris_earth.slice",
        mars_asset: Some("ephemeris_mars.slice"),
    },
    LineSpec {
        word: "de440",
        netloc: "ssd.jpl.nasa.gov",
        sun_asset: "ephemeris_de440_sun.slice",
        earth_asset: "ephemeris_de440_earth.slice",
        mars_asset: None,
    },
    LineSpec {
        word: "de442",
        netloc: "ssd.jpl.nasa.gov",
        sun_asset: "ephemeris_de442_sun.slice",
        earth_asset: "ephemeris_de442_earth.slice",
        mars_asset: None,
    },
    LineSpec {
        word: "inpop19a",
        netloc: "ftp.imcce.fr",
        sun_asset: "ephemeris_inpop_sun.slice",
        earth_asset: "ephemeris_inpop_earth.slice",
        mars_asset: None,
    },
    LineSpec {
        word: "epm2021",
        netloc: "ftp.iaaras.ru",
        sun_asset: "ephemeris_epm_sun.slice",
        earth_asset: "ephemeris_epm_earth.slice",
        mars_asset: None,
    },
];

struct Line {
    map: HashMap<String, BodyEphemeris>,
    map_analytic: HashMap<String, BodyEphemeris>,
    bodies: Vec<String>,
    earth_size: Option<u64>,
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn bin_path(eph_dir: &str, netloc: &str, asset: &str) -> String {
    format!("{eph_dir}/{netloc}/{asset}")
}

fn ensure_bin(path: &str, netloc: &str, asset: &str) -> Option<Vec<u8>> {
    if let Ok(bytes) = std::fs::read(path) {
        return Some(bytes);
    }
    if !path.starts_with("data/") {
        return None;
    }
    let url = format!("{netloc}/{asset}");
    let bytes = fetch_asset_bytes(&url)?;
    if let Some(parent) = Path::new(path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, &bytes);
    Some(bytes)
}

fn load_body(
    eph_dir: &str,
    netloc: &str,
    asset: &str,
    kernels: &ExactKernelPaths,
) -> Result<BodyEphemeris, String> {
    let path = bin_path(eph_dir, netloc, asset);
    let bytes = ensure_bin(&path, netloc, asset).ok_or_else(|| {
        format!("{path} void — pending (nicht_gemessen) on disk and the CDN fetch returned non-200")
    })?;
    parse_exact_ephemeris_bytes_with(&bytes, asset, kernels, &path)
}

fn analytic_eph(eph: &BodyEphemeris) -> BodyEphemeris {
    let mut c = eph.clone();
    if let Some(exact) = &c.exact {
        let mut bare = (**exact).clone();
        bare.orientation = None;
        c.exact = Some(Arc::new(bare));
    }
    if let Some(props) = c.props.as_mut() {
        props.pck = None;
    }
    c
}

fn asset_body_name(asset: &str) -> Option<&str> {
    asset
        .strip_prefix("ephemeris_")?
        .strip_suffix(".slice")
        .or_else(|| asset.strip_prefix("ephemeris_")?.strip_suffix(".spk"))
        .or_else(|| asset.strip_prefix("ephemeris_")?.strip_suffix(".bsp"))
}

fn load_line(spec: &LineSpec, eph_dir: &str, kernels: &ExactKernelPaths) -> Result<Line, String> {
    let host = dsn_host().ok_or(
        "dsn host declaration void — the earth body is pending (nicht_gemessen) for the orientation measure",
    )?;
    let sun_body = frame_origin_name().ok_or(
        "frame origin declaration void — the sun body is pending (nicht_gemessen) for the orientation measure",
    )?;
    let earth = load_body(eph_dir, spec.netloc, spec.earth_asset, kernels)?;
    let sun = load_body(eph_dir, spec.netloc, spec.sun_asset, kernels)?;
    if earth.props.is_none() || body_orientation_angles(&earth, J2000_EPOCH).is_none() {
        return Err(format!(
            "{} carries props {} and raw orientation {} — pass --pck/--gm-pck/--gfc or --bpc/--fk",
            spec.earth_asset,
            if earth.props.is_some() {
                "present"
            } else {
                "pending (nicht_gemessen)"
            },
            if body_orientation_angles(&earth, J2000_EPOCH).is_some() {
                "present"
            } else {
                "pending (nicht_gemessen)"
            },
        ));
    }
    let earth_size = std::fs::metadata(bin_path(eph_dir, spec.netloc, spec.earth_asset))
        .ok()
        .map(|m| m.len());
    let mut map = HashMap::new();
    map.insert(host.to_string(), earth);
    map.insert(sun_body.clone(), sun.clone());
    let mut map_analytic = HashMap::new();
    map_analytic.insert(host.to_string(), analytic_eph(&map[host]));
    map_analytic.insert(sun_body, sun);
    Ok(Line {
        map,
        map_analytic,
        bodies: vec![host.to_string()],
        earth_size,
    })
}

fn subsolar(body: &str, t: f64, map: &HashMap<String, BodyEphemeris>) -> Option<(f64, f64)> {
    let center = body_barycenter_position(body, t, map)?;
    let sun_body = frame_origin_name()?;
    let sun = light_time_worldline(center, t, &|s| body_barycenter_position(&sun_body, s, map))?.0;
    icrs_to_body_surface(sun[0], sun[1], sun[2], t, body, map)
}

fn arc_deg(a_lat: f64, a_lon: f64, b_lat: f64, b_lon: f64) -> f64 {
    let dlat = (a_lat - b_lat).to_radians();
    let dlon = (a_lon - b_lon).to_radians();
    let la = a_lat.to_radians();
    let lb = b_lat.to_radians();
    let h = (dlat / 2.0).sin() * (dlat / 2.0).sin()
        + la.cos() * lb.cos() * (dlon / 2.0).sin() * (dlon / 2.0).sin();
    2.0 * h.sqrt().min(1.0).asin() * RAD_DEG
}

fn arc_km(a_lat: f64, a_lon: f64, b_lat: f64, b_lon: f64) -> f64 {
    arc_deg(a_lat, a_lon, b_lat, b_lon) * std::f64::consts::PI * EARTH_MEAN_RADIUS_M
        / 180.0
        / 1000.0
}

fn median(vals: &[f64]) -> Option<f64> {
    if vals.is_empty() {
        return None;
    }
    let mut s = vals.to_vec();
    s.sort_by(f64::total_cmp);
    Some(s[s.len() / 2])
}

fn granule_span(eph: &BodyEphemeris) -> Option<(f64, f64)> {
    exact_ephemeris_coverage_jd(eph)
}

fn elevation_via(station: [f64; 3], center: [f64; 3], sun: [f64; 3]) -> Option<f64> {
    let up = sub(station, center);
    let los = sub(sun, station);
    let nu = norm(up);
    let nl = norm(los);
    if nu > 0.0 && nl > 0.0 && nu.is_finite() && nl.is_finite() {
        Some(
            (dot(los, up) / (nu * nl))
                .clamp(-1.0, 1.0)
                .asin()
                .to_degrees(),
        )
    } else {
        None
    }
}

fn station_sun_elevation(
    body: &str,
    lat: f64,
    lon: f64,
    alt: f64,
    t: f64,
    map: &HashMap<String, BodyEphemeris>,
) -> Option<f64> {
    let station = body_fixed_to_icrs(body, lat, lon, alt, t, map)?;
    let center = body_barycenter_position(body, t, map)?;
    let sun_body = frame_origin_name()?;
    let sun = light_time_worldline(station, t, &|s| body_barycenter_position(&sun_body, s, map))?.0;
    elevation_via(station, center, sun)
}

fn textbook_sun_elevation(
    body: &str,
    lat: f64,
    lon: f64,
    t: f64,
    map: &HashMap<String, BodyEphemeris>,
) -> Option<f64> {
    let center = body_barycenter_position(body, t, map)?;
    let sun_body = frame_origin_name()?;
    let sun = light_time_worldline(center, t, &|s| body_barycenter_position(&sun_body, s, map))?.0;
    let v = sub(sun, center);
    let r = norm(v);
    if !(r > 0.0 && r.is_finite()) {
        return None;
    }
    let dec = (v[2] / r).clamp(-1.0, 1.0).asin().to_degrees();
    let mut ra = v[1].atan2(v[0]).to_degrees();
    if ra < 0.0 {
        ra += 360.0;
    }
    let jd = J2000_EPOCH + t / DAY_S;
    let props = map.get(body)?.props.as_ref()?;
    let gmst = (props.w0_deg + props.dw_dt_deg_per_day * (jd - 2451545.0)).rem_euclid(360.0);
    let lst = (gmst + lon).rem_euclid(360.0);
    let mut ha = (lst - ra).rem_euclid(360.0);
    if ha > 180.0 {
        ha -= 360.0;
    }
    let sinel = lat.to_radians().sin() * dec.to_radians().sin()
        + lat.to_radians().cos() * dec.to_radians().cos() * ha.to_radians().cos();
    Some(sinel.clamp(-1.0, 1.0).asin().to_degrees())
}

fn fmt_opt(v: Option<f64>) -> String {
    match v {
        Some(x) => format!("{x:.3}"),
        None => "-".to_string(),
    }
}

fn main() {
    let Some(host) = dsn_host() else {
        eprintln!("orientation: dsn host declaration void");
        return;
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kernels = ExactKernelPaths::from_args(&args);
    let eph_dir = match arg_value(&args, "--eph-dir") {
        Some(d) => d,
        None => "data".to_string(),
    };
    let Some(lsk) = embedded_lsk() else {
        eprintln!(
            "orientation: the embedded LSK carries no naif0012 table — the TDB axis stays unconverted"
        );
        return;
    };
    let Some(t_anchor) = lsk.unix_to_tdb(ANCHOR_UNIX) else {
        eprintln!("orientation: the anchor date reads void on the leap table");
        return;
    };
    println!(
        "=== orientation — sub-solar point on the matrix path against the analytic IAU path, real bins ==="
    );
    println!("anchor 2017-08-21T18:26:40Z (tdb {t_anchor:.3} s past J2000)");

    for spec in &LINES {
        let mut line = match load_line(spec, &eph_dir, &kernels) {
            Ok(l) => l,
            Err(e) => {
                println!("orientation {}: {e}", spec.word);
                continue;
            }
        };
        if let Some(ma) = spec.mars_asset {
            match load_body(&eph_dir, spec.netloc, ma, &kernels) {
                Ok(mars) => {
                    let Some(mars_name) = asset_body_name(ma) else {
                        println!("orientation {}: {ma} carries no body name", spec.word);
                        continue;
                    };
                    if mars.props.is_none() || body_orientation_angles(&mars, J2000_EPOCH).is_none()
                    {
                        println!(
                            "orientation {}: {ma} carries no raw props / orientation — mars pending",
                            spec.word
                        );
                    } else {
                        line.map.insert(mars_name.to_string(), mars.clone());
                        line.map_analytic
                            .insert(mars_name.to_string(), analytic_eph(&mars));
                        line.bodies.push(mars_name.to_string());
                    }
                }
                Err(e) => println!("orientation {}: {e}", spec.word),
            }
        }
        let earth = &line.map[host];
        let (lo, hi) = match granule_span(earth) {
            Some(s) => s,
            None => {
                println!("orientation {}: no granule coverage", spec.word);
                continue;
            }
        };
        let size = match line.earth_size {
            Some(s) => s.to_string(),
            None => "size-pending (nicht_gemessen)".to_string(),
        };
        let slices = earth.exact.as_ref().map_or(0, |x| x.slice_count());
        println!(
            "orientation {}: earth source {} B, {slices} exact slices, raw orientation present, span jd [{lo:.3}..{hi:.3}]; bodies {}",
            spec.word,
            size,
            line.bodies.join(" "),
        );
        for body in &line.bodies {
            let mut deltas: Vec<f64> = Vec::new();
            let mut absent = 0usize;
            for k in 0..SWEEP_SAMPLES {
                let frac = k as f64 / (SWEEP_SAMPLES - 1) as f64;
                let jd = lo + frac * (hi - lo);
                let t = (jd - J2000_EPOCH) * DAY_S;
                match (
                    subsolar(body, t, &line.map),
                    subsolar(body, t, &line.map_analytic),
                ) {
                    (Some((mlat, mlon)), Some((alat, alon))) => {
                        deltas.push(arc_km(mlat, mlon, alat, alon));
                    }
                    _ => absent += 1,
                }
            }
            let present = deltas.len();
            if present == 0 {
                println!(
                    "orientation {} {body}: sweep 0/{SWEEP_SAMPLES} present — the sub-solar stays pending (teil_datensatz) over the span",
                    spec.word,
                );
            } else {
                let max = deltas.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                let med = median(&deltas).unwrap();
                println!(
                    "orientation {} {body}: sweep {present}/{SWEEP_SAMPLES} present, delta max {max:.1} km median {med:.1} km ({absent} pending (nicht_gemessen))",
                    spec.word,
                );
            }
            match (
                subsolar(body, t_anchor, &line.map),
                subsolar(body, t_anchor, &line.map_analytic),
            ) {
                (Some((mlat, mlon)), Some((alat, alon))) => println!(
                    "orientation {} {body} anchor: matrix ({mlat:.4} {mlon:.4}) analytic ({alat:.4} {alon:.4}) delta {:.1} km",
                    spec.word,
                    arc_km(mlat, mlon, alat, alon),
                ),
                _ => println!(
                    "orientation {} {body} anchor: pending (nicht_gemessen) at tdb {t_anchor:.3}",
                    spec.word,
                ),
            }
        }
        if line.bodies.iter().any(|b| b == host) {
            let (lat, lon, alt) = dsn_station(43).unwrap();
            let el_analytic =
                station_sun_elevation(host, lat, lon, alt, t_anchor, &line.map_analytic);
            let el_matrix = station_sun_elevation(host, lat, lon, alt, t_anchor, &line.map);
            let el_textbook = textbook_sun_elevation(host, lat, lon, t_anchor, &line.map);
            println!(
                "orientation {} DSS43 anchor: sun elevation analytic {} matrix {} textbook {} deg",
                spec.word,
                fmt_opt(el_analytic),
                fmt_opt(el_matrix),
                fmt_opt(el_textbook),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GATE_ELEVATION_DEG: f64 = 1.0;

    fn local_bins_present(eph_dir: &str, netloc: &str, assets: &[&str]) -> bool {
        assets
            .iter()
            .all(|a| std::path::Path::new(&bin_path(eph_dir, netloc, a)).exists())
    }

    #[test]
    fn lehrbuch_gate_de441_anchor() {
        let Some(host) = dsn_host() else {
            return;
        };
        let spec = &LINES[0];
        if !local_bins_present("data", spec.netloc, &[spec.sun_asset, spec.earth_asset]) {
            return;
        }
        let kernels = ExactKernelPaths::default();
        let Ok(line) = load_line(spec, "data", &kernels) else {
            return;
        };
        let Some(lsk) = embedded_lsk() else {
            return;
        };
        let Some(t) = lsk.unix_to_tdb(ANCHOR_UNIX) else {
            return;
        };
        let (lat, lon, alt) = dsn_station(43).unwrap();
        let el_analytic = station_sun_elevation(host, lat, lon, alt, t, &line.map_analytic).expect(
            "lehrbuch gate: the analytic-path DSS43 sun elevation reads pending (nicht_gemessen)",
        );
        let el_textbook = textbook_sun_elevation(host, lat, lon, t, &line.map)
            .expect("lehrbuch gate: the textbook sun elevation reads pending (nicht_gemessen)");
        assert!(
            (el_analytic - el_textbook).abs() < GATE_ELEVATION_DEG,
            "lehrbuch gate: analytic-path DSS43 sun elevation {el_analytic:.3} deg drifts from the textbook {el_textbook:.3} deg beyond {GATE_ELEVATION_DEG} deg"
        );
    }
}
