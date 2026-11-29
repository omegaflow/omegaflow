use std::env;

use omegaflow::archivar::ephemeris_slice::{
    chain_pairs, slice_kernel, write_container,
};
use omegaflow::cdn::upload_release;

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
            "usage: de_slice_compiler --kernel <file.bsp> --target <id> --out <file.eph2>\n\
             \x20 --window-start <jd> --window-years <n> [--all-segments] [--upload --tag <release>]\n\
             \n\
             Copies the type 2/3 records of the target's chain into an EPH2 container.\n\
             Without --all-segments only the segments the chain needs are kept."
        );
        return;
    }

    let kernel = required(&args, "--kernel");
    let target: i32 = number(&args, "--target");
    let out = required(&args, "--out");
    let start_jd: f64 = number(&args, "--window-start");
    let years: f64 = number(&args, "--window-years");
    let all = args.iter().any(|a| a == "--all-segments");

    let (mut slices, unsupported) = match slice_kernel(&kernel) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("de_slice: {kernel} liest nicht: {e}");
            std::process::exit(2);
        }
    };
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
        let before = slices.len();
        slices.retain(|s| pairs.contains(&(s.target, s.center)));
        println!(
            "de_slice: chain keeps {} of {} segments",
            slices.len(),
            before
        );
    }

    if let Err(e) = write_container(&out, &slices) {
        eprintln!("de_slice: {out} schreibt nicht: {e}");
        std::process::exit(2);
    }
    let words: usize = slices.iter().map(|s| s.words.len()).sum();
    println!(
        "de_slice: {out} — {} segments, {words} words, {unsupported} types not copied",
        slices.len()
    );

    if args.iter().any(|a| a == "--upload") {
        let tag = required(&args, "--tag");
        if upload_release(&tag, &out) {
            println!("de_slice: {out} uploaded to {tag}");
        } else {
            eprintln!("de_slice: {out} not uploaded");
            std::process::exit(1);
        }
    }
}
