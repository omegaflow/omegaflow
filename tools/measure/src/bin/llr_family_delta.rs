use std::env;
use std::fs;

use omegaflow::archivar::ephemeris_slice::{chain_position, read_container};
use omegaflow::archivar::llr::parse_crd;
use omegaflow::archivar::lsk;
use omegaflow::archivar::types::C_LIGHT;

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
            eprintln!("llr_family_delta: {name} fehlt");
            std::process::exit(2);
        }
    }
}

fn families(args: &[String]) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--family" {
            if let Some(spec) = args.get(i + 1) {
                if let Some((name, paths)) = spec.split_once('=') {
                    out.push((
                        name.to_string(),
                        paths.split(',').map(|p| p.to_string()).collect(),
                    ));
                }
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    values[values.len() / 2]
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!(
            "usage: llr_family_delta --np <file.np2> --lsk <naif.tls>\n\
             \x20 --family <name>=<file.eph2>[,<file.eph2>] [--family …] --reference <name>\n\
             \n\
             For every normal point it evaluates the geocentric Moon in each family and\n\
             prints the family difference against the reference in picoseconds and\n\
             millimetres. Station, refraction and Shapiro cancel in the difference; this\n\
             is the model distance, not the absolute residual."
        );
        return;
    }

    let np_path = required(&args, "--np");
    let lsk_path = required(&args, "--lsk");
    let reference = required(&args, "--reference");
    let specs = families(&args);
    if specs.len() < 2 {
        eprintln!("llr_family_delta: at least two families are needed");
        std::process::exit(2);
    }

    let lsk_text = match fs::read_to_string(&lsk_path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("llr_family_delta: {lsk_path} liest nicht: {e}");
            std::process::exit(2);
        }
    };
    let Some(leap) = lsk::parse(&lsk_text) else {
        eprintln!("llr_family_delta: {lsk_path} traegt keine Schaltsekunden");
        std::process::exit(2);
    };

    let np_bytes = match fs::read(&np_path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("llr_family_delta: {np_path} liest nicht: {e}");
            std::process::exit(2);
        }
    };
    let Some(points) = parse_crd(&np_bytes) else {
        eprintln!("llr_family_delta: {np_path} ist kein CRD");
        std::process::exit(2);
    };

    let mut loaded: Vec<(String, Vec<omegaflow::archivar::ephemeris_slice::Slice>)> = Vec::new();
    for (name, paths) in &specs {
        let mut slices = Vec::new();
        for path in paths {
            match read_container(path) {
                Ok(mut part) => slices.append(&mut part),
                Err(e) => {
                    eprintln!("llr_family_delta: {path} liest nicht: {e}");
                    std::process::exit(2);
                }
            }
        }
        loaded.push((name.clone(), slices));
    }
    let Some((ref_name, ref_slices)) = loaded.iter().find(|(n, _)| n == &reference) else {
        eprintln!("llr_family_delta: reference {reference} is not among the families");
        std::process::exit(2);
    };

    let mut used = 0usize;
    let mut results: Vec<(String, Vec<f64>, Vec<f64>)> = loaded
        .iter()
        .filter(|(n, _)| n != ref_name)
        .map(|(n, _)| (n.clone(), Vec::new(), Vec::new()))
        .collect();

    for point in &points {
        let Some(unix) = point.epoch_utc else {
            continue;
        };
        let Some(tdb) = leap.unix_to_tdb(unix) else {
            continue;
        };
        let Some(moon_ref) = chain_position(ref_slices, 301, tdb) else {
            continue;
        };
        let Some(earth_ref) = chain_position(ref_slices, 399, tdb) else {
            continue;
        };
        let geo_ref = [
            moon_ref[0] - earth_ref[0],
            moon_ref[1] - earth_ref[1],
            moon_ref[2] - earth_ref[2],
        ];
        let norm = (geo_ref[0] * geo_ref[0] + geo_ref[1] * geo_ref[1] + geo_ref[2] * geo_ref[2]).sqrt();
        if !(norm > 0.0) {
            continue;
        }
        let unit = [geo_ref[0] / norm, geo_ref[1] / norm, geo_ref[2] / norm];
        used += 1;
        for (index, (_, slices)) in loaded.iter().filter(|(n, _)| n != ref_name).enumerate() {
            let Some(moon) = chain_position(slices, 301, tdb) else {
                continue;
            };
            let Some(earth) = chain_position(slices, 399, tdb) else {
                continue;
            };
            let geo = [
                moon[0] - earth[0],
                moon[1] - earth[1],
                moon[2] - earth[2],
            ];
            let dx = geo[0] - geo_ref[0];
            let dy = geo[1] - geo_ref[1];
            let dz = geo[2] - geo_ref[2];
            let delta_km = dx * unit[0] + dy * unit[1] + dz * unit[2];
            let delta_s = 2.0 * delta_km * 1000.0 / C_LIGHT;
            let magnitude_s = 2.0 * (dx * dx + dy * dy + dz * dz).sqrt() * 1000.0 / C_LIGHT;
            results[index].1.push(delta_s * 1e12);
            results[index].2.push(magnitude_s * 1e12);
        }
    }

    if used == 0 {
        eprintln!("llr_family_delta: no normal point could be evaluated");
        std::process::exit(1);
    }

    println!(
        "llr_family_delta — reference {ref_name}, {used} normal points, difference along the line of sight"
    );
    println!("family            n    proj_ps    mag_ps    max_ps      max_mm");
    for (name, projected, magnitudes) in &mut results {
        if projected.is_empty() {
            println!("{name:<16} {used:>6}          —         —         —           —");
            continue;
        }
        let mut copy = projected.clone();
        let med_proj = median(&mut copy);
        let mut mag_copy = magnitudes.clone();
        let med_mag = median(&mut mag_copy);
        let max_abs = magnitudes.iter().cloned().fold(0.0_f64, |a, b| a.max(b));
        println!(
            "{name:<16} {:>6} {:>10.1} {:>9.1} {:>9.1} {:>11.3}",
            projected.len(),
            med_proj,
            med_mag,
            max_abs,
            max_abs * 1e-12 * C_LIGHT / 2.0 * 1000.0
        );
    }
}
