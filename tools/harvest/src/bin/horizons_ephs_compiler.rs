use std::collections::BTreeMap;
use std::env;
use std::fs;

use omegaflow::archivar::ephemeris_slice::{Slice, write_container};
use omegaflow::archivar::sha256::sha256_hex;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn required(args: &[String], name: &str) -> String {
    match arg(args, name) {
        Some(v) => v,
        None => {
            eprintln!("horizons_ephs: {name} fehlt");
            std::process::exit(2);
        }
    }
}

fn number<T: std::str::FromStr>(args: &[String], name: &str) -> T {
    let raw = required(args, name);
    match raw.parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("horizons_ephs: {name} ist keine Zahl");
            std::process::exit(2);
        }
    }
}

fn read_horizons_csv(path: &str, rows: &mut BTreeMap<i64, [f64; 6]>) -> Result<usize, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut in_data = false;
    let mut add = 0usize;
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
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() < 8 {
            continue;
        }
        let jd: f64 = match cols[0].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let mut state = [0.0_f64; 6];
        let mut ok = true;
        for (axis, col) in cols[2..8].iter().enumerate() {
            match col.parse::<f64>() {
                Ok(v) if v.is_finite() => state[axis] = v,
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || !jd.is_finite() {
            continue;
        }
        let key = (jd * 86_400.0).round() as i64;
        rows.entry(key).or_insert(state);
        add += 1;
    }
    Ok(add)
}

fn chebyshev_basis(tau: f64, degree: usize) -> Vec<f64> {
    let mut out = vec![0.0_f64; degree + 1];
    out[0] = 1.0;
    if degree >= 1 {
        out[1] = tau;
    }
    for j in 2..=degree {
        out[j] = 2.0 * tau * out[j - 1] - out[j - 2];
    }
    out
}

fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<Vec<f64>>) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let cols = b[0].len();
    for i in 0..n {
        let mut pivot = i;
        for r in i + 1..n {
            if a[r][i].abs() > a[pivot][i].abs() {
                pivot = r;
            }
        }
        if a[pivot][i].abs() < 1e-14 {
            return None;
        }
        if pivot != i {
            a.swap(i, pivot);
            b.swap(i, pivot);
        }
        let diag = a[i][i];
        for c in i..n {
            a[i][c] /= diag;
        }
        for c in 0..cols {
            b[i][c] /= diag;
        }
        for r in 0..n {
            if r == i {
                continue;
            }
            let factor = a[r][i];
            if factor == 0.0 {
                continue;
            }
            for c in i..n {
                a[r][c] -= factor * a[i][c];
            }
            for c in 0..cols {
                b[r][c] -= factor * b[i][c];
            }
        }
    }
    Some(b)
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!(
            "usage: horizons_ephs_compiler --csv <horizons vectors csv> [--csv ...]\n\
             \x20 --out <file.slice> --target <id> --center <id>\n\
             \x20 [--interval-days <n>] [--degree <n>] [--expect-sha256 <hex>]\n\
             \n\
             Compiles Horizons VECTORS CSV rows into a Type-3 EPHS slice."
        );
        return;
    }
    let csvs: Vec<String> = args
        .windows(2)
        .filter(|w| w[0] == "--csv")
        .map(|w| w[1].clone())
        .collect();
    if csvs.is_empty() {
        eprintln!("horizons_ephs: --csv fehlt");
        std::process::exit(2);
    }
    let out = required(&args, "--out");
    let target: i32 = number(&args, "--target");
    let center: i32 = number(&args, "--center");
    let interval: f64 = arg(&args, "--interval-days")
        .map(|v| v.parse().unwrap_or(64.0))
        .unwrap_or(64.0);
    let degree: usize = arg(&args, "--degree")
        .map(|v| v.parse().unwrap_or(12))
        .unwrap_or(12);
    if !(interval > 0.0) || degree < 2 || degree > 24 {
        eprintln!("horizons_ephs: interval or degree out of range");
        std::process::exit(2);
    }

    let mut rows: BTreeMap<i64, [f64; 6]> = BTreeMap::new();
    for path in &csvs {
        if let Err(e) = read_horizons_csv(path, &mut rows) {
            eprintln!("horizons_ephs: {e}");
            std::process::exit(2);
        }
    }
    if rows.len() < degree + 2 {
        eprintln!("horizons_ephs: too few samples ({})", rows.len());
        std::process::exit(2);
    }
    let samples: Vec<(f64, [f64; 6])> = rows
        .into_iter()
        .map(|(key, state)| (key as f64 / 86_400.0, state))
        .collect();
    let start_jd = samples[0].0;
    let end_jd = samples[samples.len() - 1].0;
    let span = end_jd - start_jd;
    if span <= 0.0 {
        eprintln!("horizons_ephs: samples span no time");
        std::process::exit(2);
    }
    let count = (span / interval).ceil() as usize;
    if count == 0 {
        eprintln!("horizons_ephs: no record interval");
        std::process::exit(2);
    }
    let step = span / count as f64;
    let width = degree + 1;
    let record_size = 2 + 6 * width;
    let mut words: Vec<f64> = Vec::with_capacity(count * record_size + 4);
    let mut max_pos_err = 0.0_f64;
    let mut max_vel_err = 0.0_f64;

    for index in 0..count {
        let a = start_jd + index as f64 * step;
        let b = if index + 1 == count {
            end_jd
        } else {
            start_jd + (index + 1) as f64 * step
        };
        let a_et = (a - 2_451_545.0) * 86_400.0;
        let b_et = (b - 2_451_545.0) * 86_400.0;
        let mid_et = (a_et + b_et) / 2.0;
        let radius_et = (b_et - a_et) / 2.0 + 1e-6;
        let inside: Vec<(f64, [f64; 6])> = samples
            .iter()
            .filter(|(jd, _)| *jd >= a - 1e-7 && *jd <= b + 1e-7)
            .cloned()
            .collect();
        if inside.len() < width {
            eprintln!(
                "horizons_ephs: record {index} has only {} samples",
                inside.len()
            );
            std::process::exit(2);
        }
        let mut normal = vec![vec![0.0_f64; width]; width];
        let mut rhs = vec![vec![0.0_f64; 6]; width];
        for (jd, state) in &inside {
            let et = (*jd - 2_451_545.0) * 86_400.0;
            let tau = (et - mid_et) / radius_et;
            let basis = chebyshev_basis(tau, degree);
            for j in 0..width {
                for k in 0..width {
                    normal[j][k] += basis[j] * basis[k];
                }
                for axis in 0..6 {
                    rhs[j][axis] += basis[j] * state[axis];
                }
            }
        }
        let Some(coeffs) = solve(normal, rhs) else {
            eprintln!("horizons_ephs: record {index} singular");
            std::process::exit(2);
        };
        let mut record = Vec::with_capacity(record_size);
        record.push(mid_et);
        record.push(radius_et);
        for axis in 0..6 {
            for j in 0..width {
                record.push(coeffs[j][axis]);
            }
        }
        words.extend(record);
    }
    words.extend_from_slice(&[
        (start_jd - 2_451_545.0) * 86_400.0,
        step * 86_400.0,
        record_size as f64,
        count as f64,
    ]);

    let slice = Slice {
        target,
        center,
        data_type: 3,
        start_et: (start_jd - 2_451_545.0) * 86_400.0,
        end_et: (end_jd - 2_451_545.0) * 86_400.0,
        words,
        degree,
        axes: 6,
    };
    for (jd, state) in &samples {
        let et = (*jd - 2_451_545.0) * 86_400.0;
        let Some(got) = slice.state6(et) else {
            eprintln!("horizons_ephs: slice does not evaluate at JD {jd}");
            std::process::exit(2);
        };
        for axis in 0..3 {
            max_pos_err = max_pos_err.max((got[axis] - state[axis]).abs());
            max_vel_err = max_vel_err.max((got[3 + axis] - state[3 + axis]).abs());
        }
    }
    if let Err(e) = write_container(&out, &[slice]) {
        eprintln!("horizons_ephs: {out} schreibt nicht: {e}");
        std::process::exit(2);
    }
    let bytes = match fs::read(&out) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("horizons_ephs: {out} liest nicht: {e}");
            std::process::exit(2);
        }
    };
    let digest = sha256_hex(&bytes);
    println!(
        "horizons_ephs: {out} — {count} records, JD {start_jd}..{end_jd}, max_pos_err {max_pos_err:.6} km, max_vel_err {max_vel_err:.9} km/s, sha256 {digest}"
    );
    if max_pos_err > 1e-3 || max_vel_err > 1e-6 {
        eprintln!("horizons_ephs: fit residual above threshold");
        std::process::exit(2);
    }
    if let Some(expected) = arg(&args, "--expect-sha256")
        && digest != expected
    {
        eprintln!("horizons_ephs: sha256 {digest} weicht ab von {expected}");
        std::process::exit(2);
    }
}
