use std::collections::HashMap;

use omegaflow::archivar::{
    BodyEphemeris, ExactKernelPaths, J2000_EPOCH, body_barycenter_position, body_fixed_to_icrs,
    exact_ephemeris_coverage_jd, load_exact_ephemeris_path,
};
use omegaflow::odp::dsn_host;

const LAT_DEG: f64 = -22.534444444;
const LON_DEG: f64 = -45.5825;
const ALT_M: f64 = 1810.7;
const SAMPLES: usize = 120;

fn earth_name() -> Option<String> {
    omegaflow::ephemeris::body_table()
        .into_iter()
        .find(|(id, _)| *id == 399)
        .map(|(_, body)| body.name)
}

fn load(path: &str, kernels: &ExactKernelPaths) -> Option<BodyEphemeris> {
    let name = earth_name()?;
    load_exact_ephemeris_path(path, &name, kernels).ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kernels = ExactKernelPaths::from_args(&args);
    let mut bins: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i].as_str() == "--ephemeris" || args[i].as_str() == "--bin" {
            let word = match args.get(i + 1) {
                Some(w) => w.clone(),
                None => String::new(),
            };
            let path = match args.get(i + 2) {
                Some(p) => p.clone(),
                None => String::new(),
            };
            if !word.is_empty() && !path.is_empty() {
                bins.push((word, path));
            }
            i += 2;
        }
        i += 1;
    }
    if bins.is_empty() {
        bins.push((
            "de441".to_string(),
            "sources/ssd.jpl.nasa.gov/ephemeris_earth.slice".to_string(),
        ));
        bins.push((
            "inpop19a".to_string(),
            "sources/ftp.imcce.fr/ephemeris_inpop_earth.slice".to_string(),
        ));
        bins.push((
            "epm2021".to_string(),
            "sources/ftp.iaaras.ru/ephemeris_epm_earth.slice".to_string(),
        ));
    }
    for (word, path) in &bins {
        let Some(eph) = load(path, &kernels) else {
            println!("{word}: {} reads unparsed or rejected", path);
            continue;
        };
        let Some((lo, hi)) = exact_ephemeris_coverage_jd(&eph) else {
            println!("{word}: no exact slice coverage");
            continue;
        };
        let slices = eph.exact.as_ref().map_or(0, |e| e.slice_count());
        let props = eph.props.as_ref();
        match props {
            Some(p) => println!(
                "{word}: {slices} exact slices, radius_m {:.1} m, flattening {:?}, radii_b {:?} m, radii_c {:?} m, gm {:?}",
                p.radius_m, p.flattening, p.radii_b, p.radii_c, p.gm,
            ),
            None => {
                println!("{word}: {slices} exact slices, props pending (nicht_gemessen) (pending)")
            }
        }
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            println!("{word}: no exact slice coverage");
            continue;
        }
        let Some(host) = dsn_host() else {
            println!("{word}: host declaration void — the body-fixed audit stays unmeasured");
            continue;
        };
        let mut map: HashMap<String, BodyEphemeris> = HashMap::new();
        map.insert(host.to_string(), eph);
        let mut own = 0usize;
        let mut absent = 0usize;
        let mut geo_absent = 0usize;
        for k in 0..SAMPLES {
            let frac = k as f64 / (SAMPLES - 1) as f64;
            let jd = lo + frac * (hi - lo);
            let tdb = (jd - J2000_EPOCH) * 86400.0;
            if body_barycenter_position(host, tdb, &map).is_none() {
                geo_absent += 1;
                continue;
            }
            if body_fixed_to_icrs(host, LAT_DEG, LON_DEG, ALT_M, tdb, &map).is_some() {
                own += 1;
            } else {
                absent += 1;
            }
        }
        println!(
            "{word}: {own}/{SAMPLES} body-fixed present, {absent} pending (nicht_gemessen), {geo_absent} pending (teil_datensatz), geocenter over jd [{lo:.3}, {hi:.3}]",
        );
    }
}
