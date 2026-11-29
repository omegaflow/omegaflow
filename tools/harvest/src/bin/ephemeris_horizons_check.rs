use std::collections::HashMap;

use omegaflow::archivar::J2000_EPOCH;
use omegaflow::archivar::ephemeris::state_ssb_multi;
use omegaflow::archivar::ephemeris_slice::{chain_position, read_container};
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::motion::{
    BodyEphemeris, body_barycenter_position, parse_ephemeris_binary,
};
use omegaflow::bsp_reader::spk::SpkFile;

const CDN_BASE: &str = "https://github.com/omegaflow/sources/releases/download/ssd.jpl.nasa.gov";
const HORIZONS_API: &str = "https://ssd.jpl.nasa.gov/api/horizons.api";
const HALLEY_SOLUTION_EPOCH_JD: f64 = 2439875.5;

const HORIZONS_BODIES: &str = include_str!("../data/horizons_bodies.tsv");

fn horizons_bodies() -> Vec<(&'static str, &'static str)> {
    HORIZONS_BODIES
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let mut p = l.split_whitespace();
            Some((p.next()?, p.next()?))
        })
        .collect()
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn load_ephemeris(name: &str, args: &[String]) -> Option<BodyEphemeris> {
    let bytes = match arg_value(args, "--ephem") {
        Some(p) => std::fs::read(&p).ok(),
        None => {
            let url = format!("{}/ephemeris_{}.bin", CDN_BASE, name);
            fetch_raw_bytes(&url).or_else(|| std::fs::read(format!("ephemeris_{}.bin", name)).ok())
        }
    };
    bytes.and_then(|b| parse_ephemeris_binary(&b))
}

fn horizons_vectors(
    command: &str,
    start_jd: f64,
    stop_jd: f64,
    step_days: f64,
) -> Option<Vec<(f64, [f64; 3])>> {
    let url = format!(
        "{}?format=text&COMMAND='{}'&CENTER='500@0'&MAKE_EPHEM='YES'&EPHEM_TYPE='VECTORS'\
         &START_TIME='JD{}'&STOP_TIME='JD{}'&STEP_SIZE='{}d'\
         &REF_PLANE='FRAME'&VEC_TABLE='2'&OUT_UNITS='KM-S'&CSV_FORMAT='YES'",
        HORIZONS_API, command, start_jd, stop_jd, step_days
    );
    let bytes = fetch_raw_bytes(&url)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut out = Vec::new();
    let mut in_data = false;
    for line in text.lines() {
        if line.starts_with("$$SOE") {
            in_data = true;
            continue;
        }
        if line.starts_with("$$EOE") {
            break;
        }
        if !in_data {
            continue;
        }
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 8 {
            continue;
        }
        let (Ok(jd), Ok(x), Ok(y), Ok(z)) = (
            cols[0].trim().parse::<f64>(),
            cols[2].trim().parse::<f64>(),
            cols[3].trim().parse::<f64>(),
            cols[4].trim().parse::<f64>(),
        ) else {
            continue;
        };
        if ![jd, x, y, z].iter().all(|v| v.is_finite()) {
            continue;
        }
        out.push((jd, [x * 1000.0, y * 1000.0, z * 1000.0]));
    }
    if out.is_empty() { None } else { Some(out) }
}

fn extract_solution_epoch(text: &str) -> Option<f64> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(pos) = line.find("EPOCH=") {
            let rest = &line[pos + 6..];
            let first = rest.split_whitespace().next()?;
            return first.parse().ok();
        }
    }
    None
}

fn check_halley_calibration() {
    let url = format!(
        "{}?format=text&COMMAND='{}'&CENTER='500@0'&MAKE_EPHEM='YES'&EPHEM_TYPE='ELEMENTS'\
         &START_TIME='JD2439875.5'&STOP_TIME='JD2439875.5'&STEP_SIZE='1d'",
        HORIZONS_API, "90000030"
    );
    let Some(bytes) = fetch_raw_bytes(&url) else {
        eprintln!("halley: Horizons elements request void — calibration not measured");
        return;
    };
    let text = String::from_utf8_lossy(&bytes);
    match extract_solution_epoch(&text) {
        Some(epoch) => {
            let delta_days = epoch - HALLEY_SOLUTION_EPOCH_JD;
            eprintln!(
                "halley: solution epoch {epoch:.4} JD — JPL#75 EPOCH 1968-01-20 ({HALLEY_SOLUTION_EPOCH_JD:.4} JD), delta {delta_days:+.4} d"
            );
        }
        None => eprintln!(
            "halley: solution epoch absent from the Horizons header — calibration not measured"
        ),
    }
}

fn check(name: &str, command: &str, args: &[String]) {
    let kernel = match arg_value(args, "--kernel") {
        Some(path) => match SpkFile::open(&path) {
            Ok(spk) => Some(spk),
            Err(e) => {
                eprintln!("{name}: kernel {path} reads not: {e}");
                return;
            }
        },
        None => None,
    };
    let target: Option<i32> = command.parse().ok();
    let container = match arg_value(args, "--eph2") {
        Some(path) => match read_container(&path) {
            Ok(slices) => Some(slices),
            Err(e) => {
                eprintln!("{name}: container {path} reads not: {e}");
                return;
            }
        },
        None => None,
    };
    let mut map: HashMap<String, BodyEphemeris> = HashMap::new();
    if kernel.is_none() && container.is_none() {
        let Some(eph) = load_ephemeris(name, args) else {
            eprintln!("{name}: ephemeris_{name}.bin absent or carries no CF-86 contract");
            return;
        };
        map.insert(name.to_string(), eph);
    }
    let source = if kernel.is_some() {
        "kernel"
    } else if container.is_some() {
        "EPH2"
    } else {
        "Chebyshev"
    };

    let start_jd: f64 = arg_value(args, "--window-start")
        .and_then(|v| v.parse().ok())
        .unwrap_or(J2000_EPOCH);
    let years: f64 = arg_value(args, "--window-years")
        .and_then(|v| v.parse().ok())
        .unwrap_or(30.0);
    let stop_jd = start_jd + years * 365.25;
    let step_days: f64 = arg_value(args, "--step-days")
        .and_then(|v| v.parse().ok())
        .unwrap_or(10.0);

    let Some(horizons) = horizons_vectors(command, start_jd, stop_jd, step_days) else {
        eprintln!("{name}: Horizons request void");
        return;
    };

    let mut uncovered = 0usize;
    let mut res: Vec<f64> = Vec::with_capacity(horizons.len());
    let mut ang: Vec<f64> = Vec::with_capacity(horizons.len());
    let mut diffs: Vec<[f64; 3]> = Vec::with_capacity(horizons.len());
    for (jd, hp) in &horizons {
        let tdb = (*jd - J2000_EPOCH) * 86400.0;
        let position = match (&kernel, &container, target) {
            (Some(spk), _, Some(id)) => {
                state_ssb_multi(std::slice::from_ref(spk), id, tdb)
                    .map(|s| [s[0] * 1000.0, s[1] * 1000.0, s[2] * 1000.0])
            }
            (None, Some(slices), Some(id)) => {
                chain_position(slices, id, tdb).map(|s| [s[0] * 1000.0, s[1] * 1000.0, s[2] * 1000.0])
            }
            _ => body_barycenter_position(name, tdb, &map),
        };
        let Some(sp) = position else {
            uncovered += 1;
            continue;
        };
        let dx = sp[0] - hp[0];
        let dy = sp[1] - hp[1];
        let dz = sp[2] - hp[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        let r = (hp[0] * hp[0] + hp[1] * hp[1] + hp[2] * hp[2]).sqrt();
        res.push(dist);
        diffs.push([dx, dy, dz]);
        if r > 0.0 {
            ang.push(dist / r * 180.0 / std::f64::consts::PI * 3600.0);
        }
    }
    if res.is_empty() {
        eprintln!(
            "{name}: {} Horizon epochs, {} uncovered — no residual (0 honored)",
            horizons.len(),
            uncovered
        );
        return;
    }
    let n = res.len();
    let mean = res.iter().sum::<f64>() / n as f64;
    let rms = (res.iter().map(|r| r * r).sum::<f64>() / n as f64).sqrt();
    let max = res.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let min = res.iter().cloned().fold(f64::INFINITY, f64::min);
    let mut sorted = res.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = sorted[n / 2];
    let ang_mean = ang.iter().sum::<f64>() / ang.len() as f64;
    let ang_max = ang.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    println!(
        "{name}: {} epochs (JD {:.1}..{:.1}, {} d step), {} uncovered — residual |{source} − Horizons|: {:.3}..{:.3} m (median {:.3}, mean {:.3}, RMS {:.3}); angle {:.4}″ mean, {:.4}″ max",
        n, start_jd, stop_jd, step_days, uncovered, min, max, median, mean, rms, ang_mean, ang_max
    );
    let offset = [
        diffs.iter().map(|d| d[0]).sum::<f64>() / n as f64,
        diffs.iter().map(|d| d[1]).sum::<f64>() / n as f64,
        diffs.iter().map(|d| d[2]).sum::<f64>() / n as f64,
    ];
    let offset_len = (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
    let mut after: Vec<f64> = diffs
        .iter()
        .map(|d| {
            let dx = d[0] - offset[0];
            let dy = d[1] - offset[1];
            let dz = d[2] - offset[2];
            (dx * dx + dy * dy + dz * dz).sqrt()
        })
        .collect();
    after.sort_by(|a, b| a.total_cmp(b));
    println!(
        "{name}: mean offset ({:+.3}, {:+.3}, {:+.3}) m, |offset| {:.3} m; after offset {:.3}..{:.3} m (median {:.3})",
        offset[0],
        offset[1],
        offset[2],
        offset_len,
        after[0],
        after[after.len() - 1],
        after[after.len() / 2]
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--halley-calibration") {
        check_halley_calibration();
        return;
    }
    let table = horizons_bodies();
    let bodies: Vec<(&str, &str)> = match arg_value(&args, "--body") {
        Some(name) => table.iter().filter(|(n, _)| *n == name).copied().collect(),
        None => table.clone(),
    };
    if bodies.is_empty() {
        eprintln!(
            "unknown body — know {}",
            table.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
        );
        return;
    }
    for (name, command) in bodies {
        check(name, command, &args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halley_solution_epoch_parses_jpl75() {
        let header = "\
JPL/HORIZONS                      1P/Halley                2026-Sep-29 09:59:53
Rec #:90000030        Soln.date: 2025-Nov-21_15:57:34   # obs: 8518 (1835-1994)

IAU76/J2000 helio. ecliptic osc. elements (au, days, deg., period=Julian yrs):

  EPOCH=  2439875.5 ! 1968-Jan-20.0000000 (TDB)    RMSW= n.a.
   EC= .9679359956953212   QR= .5748638313743413   TP= 2446469.9736161465
COMET comments
1: soln ref.= JPL#75, data arc: 1835-08-21 to 1994-01-11
";
        let epoch = extract_solution_epoch(header).expect("epoch must parse");
        assert_eq!(epoch, HALLEY_SOLUTION_EPOCH_JD);
    }
}
