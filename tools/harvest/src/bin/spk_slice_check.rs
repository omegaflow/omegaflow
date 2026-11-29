use std::env;

use omegaflow::archivar::bsp_reader::spk::SpkFile;
use omegaflow::archivar::ephemeris::state_ssb_multi;
use omegaflow::archivar::ephemeris_slice::{
    Slice, chain_pairs, chain_position, read_container, slice_kernel, write_container,
};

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
            eprintln!("spk_slice: {name} fehlt");
            std::process::exit(2);
        }
    }
}

fn number<T: std::str::FromStr>(args: &[String], name: &str) -> T {
    let raw = required(args, name);
    match raw.parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("spk_slice: {name} ist keine Zahl");
            std::process::exit(2);
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!(
            "usage: spk_slice_check --kernel <file.bsp> --target <id>\n\
             \x20 --window-start <jd> --window-years <n> --step-days <n>\n\
             \x20 [--out <file.eph2>] [--read <file.eph2>] [--chain-only] [--segments] [--list]\n\
             \n\
             Copies the type 2/3 Chebyshev records out of the kernel verbatim and\n\
             evaluates the chain from the copied words. The kernel reader is the\n\
             reference; the printed number is the difference in metres."
        );
        return;
    }

    let kernel = required(&args, "--kernel");
    let target: i32 = number(&args, "--target");
    let start_jd: f64 = number(&args, "--window-start");
    let years: f64 = number(&args, "--window-years");
    let stop_jd = start_jd + years * 365.25;
    let step: f64 = number(&args, "--step-days");

    let spk = match SpkFile::open(&kernel) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("spk_slice: {kernel} ist kein SPK: {e:?}");
            std::process::exit(2);
        }
    };

    if args.iter().any(|a| a == "--segments") {
        for seg in spk.segments() {
            println!(
                "target {} center {} type {} start {:.1} end {:.1} words {}",
                seg.target,
                seg.center,
                seg.data_type,
                seg.start_et,
                seg.end_et,
                seg.end_addr - seg.start_addr + 1
            );
        }
        return;
    }

    let (mut slices, unsupported) = match slice_kernel(&kernel) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("spk_slice: {kernel} liest nicht: {e}");
            std::process::exit(2);
        }
    };
    if slices.is_empty() {
        eprintln!("spk_slice: no type 2/3 segment copied");
        std::process::exit(2);
    }

    if args.iter().any(|a| a == "--chain-only") {
        let et = (start_jd - 2_451_545.0) * 86_400.0;
        let pairs = chain_pairs(&slices, target, et);
        let before = slices.len();
        slices.retain(|s| pairs.contains(&(s.target, s.center)));
        println!(
            "spk_slice: chain-only keeps {} of {} segments",
            slices.len(),
            before
        );
    }

    if args.iter().any(|a| a == "--list") {
        for s in &slices {
            println!(
                "target {} center {} type {} record {} degree {} start {:.1} end {:.1}",
                s.target,
                s.center,
                s.data_type,
                s.record_len(),
                s.degree,
                s.start_et,
                s.end_et
            );
        }
        return;
    }

    if let Some(out) = arg(&args, "--out") {
        if let Err(e) = write_container(&out, &slices) {
            eprintln!("spk_slice: {out} schreibt nicht: {e}");
            std::process::exit(2);
        }
        println!(
            "spk_slice: {out} written — {} segments, {} words",
            slices.len(),
            slices.iter().map(|s| s.words.len()).sum::<usize>()
        );
    }

    if let Some(path) = arg(&args, "--read") {
        let read: Vec<Slice> = match read_container(&path) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("spk_slice: {path} reads not: {e}");
                std::process::exit(2);
            }
        };
        let same = read.len() == slices.len()
            && read
                .iter()
                .zip(slices.iter())
                .all(|(a, b)| a.same_as(b));
        println!(
            "spk_slice: roundtrip {} segments, words equal: {}",
            read.len(),
            if same { "yes" } else { "no" }
        );
        slices = read;
    }

    let mut epochs = 0usize;
    let mut uncovered = 0usize;
    let mut worst = 0.0_f64;
    let mut sum = 0.0_f64;

    let mut jd = start_jd;
    while jd <= stop_jd + 1e-9 {
        let et = (jd - 2_451_545.0) * 86_400.0;
        let reference = state_ssb_multi(std::slice::from_ref(&spk), target, et);
        let copied = chain_position(&slices, target, et);
        let (Some(reference), Some(copied)) = (reference, copied) else {
            uncovered += 1;
            jd += step;
            continue;
        };
        let dx = copied[0] - reference[0];
        let dy = copied[1] - reference[1];
        let dz = copied[2] - reference[2];
        let diff = (dx * dx + dy * dy + dz * dz).sqrt() * 1000.0;
        if diff > worst {
            worst = diff;
        }
        sum += diff;
        epochs += 1;
        jd += step;
    }

    println!(
        "spk_slice: target {target} — {} segments ({unsupported} types not copied), {epochs} epochs, {uncovered} uncovered",
        slices.len()
    );
    if epochs > 0 {
        println!(
            "spk_slice: |copied words - kernel reader| max {worst:.6} m, mean {:.6} m",
            sum / epochs as f64
        );
    }
}
