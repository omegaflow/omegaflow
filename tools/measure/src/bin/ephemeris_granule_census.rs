use omegaflow::archivar::{
    BodyEphemeris, J2000_EPOCH, body_barycenter_position, exact_ephemeris_coverage_jd,
    parse_exact_ephemeris,
};
use omegaflow::lsk::days_from_civil;
use omegaflow::odp::dsn_host;
use std::collections::HashMap;

const DEFAULT_DE: &str = "sources/ssd.jpl.nasa.gov-de/ephemeris_de441_earth.slice";
const DEFAULT_INPOP: &str = "sources/ftp.imcce.fr/ephemeris_inpop_earth.slice";
const DEFAULT_EPM: &str = "sources/ftp.iaaras.ru/ephemeris_epm_earth.slice";
const DAY: f64 = 86400.0;

fn dist_km(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() / 1000.0
}

fn num(v: Option<f64>) -> String {
    match v {
        Some(x) => format!("{x:.6}"),
        None => "pending".to_string(),
    }
}

fn load(path: &str) -> Option<HashMap<String, BodyEphemeris>> {
    let bytes = std::fs::read(path).ok()?;
    let e = parse_exact_ephemeris(&bytes)?;
    let mut m = HashMap::new();
    m.insert(dsn_host()?.to_string(), e);
    Some(m)
}

fn report(word: &str, path: &str) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => {
            println!("{word}: pending (nicht_gemessen) ({path})");
            return;
        }
    };
    let e = match parse_exact_ephemeris(&bytes) {
        Some(e) => e,
        None => {
            println!("{word}: parses void ({path})");
            return;
        }
    };
    let Some(exact) = e.exact.as_ref() else {
        println!("{word}: {path} carries no exact slice source");
        return;
    };
    let slices = &exact.position.slices;
    let n = slices.len();
    let mut deg = 0usize;
    let mut records = 0usize;
    let mut types: Vec<i32> = Vec::new();
    for slice in slices.iter() {
        let width = slice.degree;
        if width > deg {
            deg = width;
        }
        let record = slice.record_len();
        if record > 0 {
            records += slice.words.len() / record;
        }
        if !types.contains(&slice.data_type) {
            types.push(slice.data_type);
        }
    }
    let (lo, hi) = exact_ephemeris_coverage_jd(&e).unwrap_or((f64::NAN, f64::NAN));
    let span_yr = (hi - lo) / 365.25;
    println!("{word}: {path}");
    println!(
        "  exact slices {n}, target {}, records {records}, data types {types:?}, degree {deg}",
        exact.target()
    );
    println!(
        "  coverage JD {}..{} ({} yr), sha256 {}",
        num(Some(lo)),
        num(Some(hi)),
        num(Some(span_yr)),
        exact.sha256.as_deref().unwrap_or("-")
    );
}

fn series(center_jd: f64, half_days: f64) {
    let de = load(DEFAULT_DE);
    let inpop = load(DEFAULT_INPOP);
    let epm = load(DEFAULT_EPM);
    let (Some(de), Some(inpop), Some(epm)) = (de, inpop, epm) else {
        println!("series: a bin is pending (nicht_gemessen)");
        return;
    };
    let step = 1.0 / 24.0;
    let n = (2.0 * half_days / step) as i64;
    let mut prev: Option<[[f64; 3]; 3]> = None;
    let mut max_step = [(0.0f64, 0.0f64); 3];
    for k in 0..=n {
        let jd = center_jd - half_days + k as f64 * step;
        let tdb = (jd - J2000_EPOCH) * DAY;
        let p = |m: &HashMap<String, BodyEphemeris>| body_barycenter_position(dsn_host()?, tdb, m);
        let (Some(a), Some(b), Some(c)) = (p(&de), p(&inpop), p(&epm)) else {
            continue;
        };
        let sub = |u: [f64; 3], v: [f64; 3]| [u[0] - v[0], u[1] - v[1], u[2] - v[2]];
        let off = [sub(a, b), sub(a, c), sub(b, c)];
        let jd_prev = jd - step;
        let straddles = (0..3).any(|i| {
            let m = [&de, &inpop, &epm][i];
            let Some(e) = m.values().next() else {
                return false;
            };
            let Some(exact) = e.exact.as_ref() else {
                return false;
            };
            exact.position.slices.iter().any(|slice| {
                let lo = slice.start_et / DAY + J2000_EPOCH;
                let hi = slice.end_et / DAY + J2000_EPOCH;
                (lo >= jd_prev && lo <= jd) || (hi >= jd_prev && hi <= jd)
            })
        });
        if let Some(po) = prev {
            if !straddles {
                for i in 0..3 {
                    let d = dist_km(po[i], off[i]);
                    if d > max_step[i].0 {
                        max_step[i] = (d, jd);
                    }
                }
            }
        }
        prev = Some(off);
    }
    println!("series around JD {center_jd:.4} ±{half_days} d, 1-h steps — largest 1-h change:");
    for (i, (v, jd)) in max_step.iter().enumerate() {
        let word = ["de-inpop", "de-epm", "inpop-epm"][i];
        println!(
            "  {word}: {v:.6} km/h at JD {jd:.4} ({:.1} mm/s)",
            v * 1.0e6 / 3600.0
        );
    }
    for (word, m) in [("de", &de), ("inpop", &inpop), ("epm", &epm)] {
        let Some(e) = m.values().next() else {
            continue;
        };
        let mut bs: Vec<f64> = Vec::new();
        if let Some(exact) = e.exact.as_ref() {
            for slice in exact.position.slices.iter() {
                for b in [
                    slice.start_et / DAY + J2000_EPOCH,
                    slice.end_et / DAY + J2000_EPOCH,
                ] {
                    if (b - center_jd).abs() <= half_days {
                        bs.push(b);
                    }
                }
            }
        }
        bs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("  {word} boundaries in window: {} {:?}", bs.len(), bs);
    }
}

 fn arg(flag: &str, args: &[String]) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|s| s.as_str()) == Some("--series") {
        let date = match arg("--date", &args) {
            Some(d) => d,
            None => {
                println!("series: --date carries no YYYY-MM-DD");
                return;
            }
        };
        let half: f64 = match arg("--half-days", &args).and_then(|s| s.parse::<f64>().ok()) {
            Some(v) if v.is_finite() && v > 0.0 => v,
            _ => {
                println!("series: --half-days carries no positive f64");
                return;
            }
        };
        let p: Vec<&str> = date.split('-').collect();
        let center_jd = p
            .get(0)
            .and_then(|y| y.parse::<i64>().ok())
            .zip(p.get(1).and_then(|m| m.parse::<i64>().ok()))
            .zip(p.get(2).and_then(|d| d.parse::<i64>().ok()))
            .and_then(|((y, m), d)| days_from_civil(y, m, d))
            .map(|days| days as f64 + 2440587.5);
        match center_jd {
            Some(jd) => series(jd, half),
            None => println!("series: --date carries no YYYY-MM-DD"),
        }
        return;
    }
    let path_or = |idx: usize, def: &str| -> String {
        match args.get(idx) {
            Some(v) => v.clone(),
            None => def.to_string(),
        }
    };
    let de = path_or(0, DEFAULT_DE);
    let inpop = path_or(1, DEFAULT_INPOP);
    let epm = path_or(2, DEFAULT_EPM);
    report("de", &de);
    report("inpop", &inpop);
    report("epm", &epm);
}
