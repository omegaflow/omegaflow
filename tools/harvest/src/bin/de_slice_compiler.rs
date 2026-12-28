use std::env;

use omegaflow::archivar::ephemeris::pck_id_of;
use omegaflow::archivar::ephemeris_slice::{
    chain_pairs, crop_slices, slice_kernel, write_container,
};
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
            eprintln!("de_slice: {name} fehlt");
            std::process::exit(2);
        }
    }
}

fn number<T: std::str::FromStr>(args: &[String], name: &str) -> T {
    let raw = required(args, name);
    match raw.parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("de_slice: {name} ist keine Zahl");
            std::process::exit(2);
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!(
            "usage: de_slice_compiler --kernel <file.bsp> [--kernel <file.bsp> ...]\n\
             \x20 --target <id> --out <file.slice> --window-start <jd> --window-years <n>\n\
             \x20 [--all-segments] [--crop-window] [--stop-at <id>]\n\
             \x20 [--with-parent-center] [--kernel-sha256 <hex> ...]\n\
             \x20 [--expect-sha256 <hex>]\n\
             \n\
             Copies the type 2/3/20/21 records of the target's chain into an EPHS container.\n\
             Without --all-segments only the segments the chain needs are kept.\n\
             With --stop-at the chain ends before the segment whose target is <id>.\n\
             With --with-parent-center the planet center slice for the chain's parent\n\
             barycenter is kept alongside the target.\n\
             With --crop-window each kept segment is reduced to the records that overlap\n\
             the requested window; the copied SPK records themselves stay unchanged.\n\
             Each --kernel-sha256 checks the matching --kernel in order; --expect-sha256\n\
             checks the written container."
        );
        return;
    }

    let kernels: Vec<String> = args
        .windows(2)
        .filter(|w| w[0] == "--kernel")
        .map(|w| w[1].clone())
        .collect();
    if kernels.is_empty() {
        required(&args, "--kernel");
    }
    let target: i32 = number(&args, "--target");
    let out = required(&args, "--out");
    let start_jd: f64 = number(&args, "--window-start");
    let years: f64 = number(&args, "--window-years");
    let all = args.iter().any(|a| a == "--all-segments");
    let crop_window = args.iter().any(|a| a == "--crop-window");
    let stop_at: Option<i32> = match arg(&args, "--stop-at") {
        Some(raw) => match raw.parse() {
            Ok(v) => Some(v),
            Err(_) => {
                eprintln!("de_slice: --stop-at ist keine Zahl");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let with_parent_center = args.iter().any(|a| a == "--with-parent-center");
    let kernel_shas: Vec<String> = args
        .windows(2)
        .filter(|w| w[0] == "--kernel-sha256")
        .map(|w| w[1].clone())
        .collect();
    if !kernel_shas.is_empty() && kernel_shas.len() != kernels.len() {
        eprintln!(
            "de_slice: {} --kernel-sha256 for {} --kernel — the check stays void",
            kernel_shas.len(),
            kernels.len()
        );
        std::process::exit(2);
    }

    let mut slices = Vec::new();
    let mut unsupported = 0usize;
    for (index, kernel) in kernels.iter().enumerate() {
        if let Some(expected) = kernel_shas.get(index) {
            let bytes = match std::fs::read(kernel) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("de_slice: {kernel} liest nicht: {e}");
                    std::process::exit(2);
                }
            };
            let actual = sha256_hex(&bytes);
            if &actual != expected {
                eprintln!("de_slice: {kernel} sha256 {actual} weicht ab von {expected}");
                std::process::exit(2);
            }
        }
        match slice_kernel(kernel) {
            Ok((mut part, bad)) => {
                slices.append(&mut part);
                unsupported += bad;
            }
            Err(e) => {
                eprintln!("de_slice: {kernel} liest nicht: {e}");
                std::process::exit(2);
            }
        }
    }
    if slices.is_empty() {
        eprintln!("de_slice: no type 2/3 segment copied");
        std::process::exit(2);
    }

    if !all {
        let stop_jd = start_jd + years * 365.25;
        let mut pairs = Vec::new();
        for jd in [start_jd, start_jd + (stop_jd - start_jd) / 2.0, stop_jd] {
            let et = (jd - 2_451_545.0) * 86_400.0;
            for pair in chain_pairs(&slices, target, et) {
                if !pairs.contains(&pair) {
                    pairs.push(pair);
                }
            }
        }
        if let Some(stop) = stop_at
            && let Some(pos) = pairs.iter().position(|&(t, _)| t == stop)
        {
            pairs.truncate(pos);
        }
        if with_parent_center {
            let mut extras = Vec::new();
            for &(target_id, center) in &pairs {
                if center == 0 {
                    continue;
                }
                let planet = pck_id_of(center);
                if planet != target_id
                    && !pairs.contains(&(planet, center))
                    && !extras.contains(&(planet, center))
                    && slices
                        .iter()
                        .any(|s| s.target == planet && s.center == center)
                {
                    extras.push((planet, center));
                }
            }
            pairs.extend(extras);
        }
        let before = slices.len();
        slices.retain(|s| pairs.contains(&(s.target, s.center)));
        println!(
            "de_slice: chain keeps {} of {} segments",
            slices.len(),
            before
        );
    }

    if crop_window {
        let stop_jd = start_jd + years * 365.25;
        let start_et = (start_jd - 2_451_545.0) * 86_400.0;
        let stop_et = (stop_jd - 2_451_545.0) * 86_400.0;
        let before = slices.len();
        slices = crop_slices(&slices, start_et, stop_et);
        println!(
            "de_slice: window keeps {} of {} segments",
            slices.len(),
            before
        );
        if slices.is_empty() {
            eprintln!("de_slice: no record overlaps the requested window");
            std::process::exit(2);
        }
    }

    if let Err(e) = write_container(&out, &slices) {
        eprintln!("de_slice: {out} schreibt nicht: {e}");
        std::process::exit(2);
    }
    let words: usize = slices.iter().map(|s| s.words.len()).sum();
    let written = match std::fs::read(&out) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("de_slice: {out} liest nicht: {e}");
            std::process::exit(2);
        }
    };
    let digest = sha256_hex(&written);
    println!(
        "de_slice: {out} — {} segments, {words} words, {unsupported} types not copied, sha256 {digest}",
        slices.len()
    );
    if let Some(expected) = arg(&args, "--expect-sha256")
        && digest != expected
    {
        eprintln!("de_slice: {out} sha256 {digest} weicht ab von {expected}");
        std::process::exit(2);
    }
}
