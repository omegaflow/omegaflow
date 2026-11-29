use std::env;
use std::fs;

use omegaflow::archivar::bsp_reader::daf::DafFile;
use omegaflow::archivar::bsp_reader::spk::SpkFile;
use omegaflow::archivar::ephemeris::state_ssb_multi;
use omegaflow::archivar::motion::chebyshev_eval_slice;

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


fn find_record(words: &[f64], size: usize, axes: usize, start_et: f64, end_et: f64) -> Option<(usize, usize)> {
    for width in 1..=48usize {
        let record = 2 + axes * width;
        if size < record {
            continue;
        }
        let count = size / record;
        if count == 0 {
            continue;
        }
        let mid0 = words[0];
        let radius0 = words[1];
        if !(radius0 > 0.0) {
            continue;
        }
        if (mid0 - radius0 - start_et).abs() > 1.0 {
            continue;
        }
        let base = (count - 1) * record;
        let mid_last = words[base];
        let radius_last = words[base + 1];
        if !(radius_last > 0.0) || mid_last <= mid0 {
            continue;
        }
        if (mid_last + radius_last - end_et).abs() > radius_last {
            continue;
        }
        return Some((record, width - 1));
    }
    None
}

struct Slice {
    target: i32,
    center: i32,
    start_et: f64,
    end_et: f64,
    words: Vec<f64>,
    record: usize,
    degree: usize,
}

impl Slice {
    fn covers(&self, et: f64) -> bool {
        self.start_et <= et && et <= self.end_et
    }

    fn state(&self, et: f64) -> Option<[f64; 3]> {
        let records = if self.record == 0 {
            return None;
        } else {
            self.words.len() / self.record
        };
        for index in 0..records {
            let base = index * self.record;
            let mid = self.words[base];
            let radius = self.words[base + 1];
            if (et - mid).abs() > radius {
                continue;
            }
            let tau = (et - mid) / radius;
            let width = self.degree + 1;
            let mut out = [0.0; 3];
            for axis in 0..3 {
                let from = base + 2 + axis * width;
                out[axis] = chebyshev_eval_slice(&self.words[from..from + width], tau);
            }
            return Some(out);
        }
        None
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!(
            "usage: spk_slice_check --kernel <file.bsp> --target <id>\n\
             \x20 --window-start <jd> --window-years <n> --step-days <n>\n\
             \n\
             Copies the type 2/3 Chebyshev records out of the kernel verbatim and\n\
             evaluates the chain from copied words only. The kernel reader is the\n\
             reference; the printed number is the difference in metres."
        );
        return;
    }

    let kernel = required(&args, "--kernel");
    let target: i32 = match required(&args, "--target").parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("spk_slice: --target is not an integer");
            std::process::exit(2);
        }
    };
    let start_jd: f64 = match required(&args, "--window-start").parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("spk_slice: --window-start is not a number");
            std::process::exit(2);
        }
    };
    let years: f64 = match required(&args, "--window-years").parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("spk_slice: --window-years is not a number");
            std::process::exit(2);
        }
    };
    let stop_jd = start_jd + years * 365.25;
    let step: f64 = match required(&args, "--step-days").parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("spk_slice: --step-days is not a number");
            std::process::exit(2);
        }
    };

    let bytes = match fs::read(&kernel) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("spk_slice: {kernel} reads not: {e}");
            std::process::exit(2);
        }
    };
    let daf = match DafFile::from_data(bytes.clone()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("spk_slice: {kernel} is not a DAF: {e:?}");
            std::process::exit(2);
        }
    };
    let spk = match SpkFile::open(&kernel) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("spk_slice: {kernel} is not an SPK: {e:?}");
            std::process::exit(2);
        }
    };

    if args.iter().any(|a| a == "--segments") {
        for seg in spk.segments() {
            println!("target {} center {} type {} start {:.1} end {:.1} words {}", seg.target, seg.center, seg.data_type, seg.start_et, seg.end_et, seg.end_addr - seg.start_addr + 1);
        }
        return;
    }

    let mut slices: Vec<Slice> = Vec::new();
    let mut copied = 0usize;
    let mut unsupported = 0usize;
    for seg in spk.segments() {
        if !matches!(seg.data_type, 2 | 3) {
            unsupported += 1;
            continue;
        }
        let start_addr = seg.start_addr;
        let end_addr = seg.end_addr;
        let words = match daf.read_doubles(start_addr, end_addr) {
            Ok(w) => w,
            Err(_) => continue,
        };
        let size = (end_addr - start_addr + 1) as usize;
        let axes = if seg.data_type == 2 { 3 } else { 6 };
        let Some((record, degree)) = find_record(&words, size, axes, seg.start_et, seg.end_et) else {
            continue;
        };
        slices.push(Slice {
            target: seg.target,
            center: seg.center,
            start_et: seg.start_et,
            end_et: seg.end_et,
            words,
            record,
            degree,
        });
        copied += 1;
    }

    if args.iter().any(|a| a == "--list") {
        for s in &slices {
            println!("target {} center {} words {} start {:.1} end {:.1}", s.target, s.center, s.record, s.start_et, s.end_et);
        }
        return;
    }

    if slices.is_empty() {
        eprintln!("spk_slice: no type 2/3 segment copied");
        std::process::exit(2);
    }

    let mut epochs = 0usize;
    let mut uncovered = 0usize;
    let mut worst = 0.0_f64;
    let mut sum = 0.0_f64;

    let mut jd = start_jd;
    while jd <= stop_jd + 1e-9 {
        let et = (jd - 2_451_545.0) * 86_400.0;
        let reference = state_ssb_multi(std::slice::from_ref(&spk), target, et);
        let mut cur = target;
        let mut total = [0.0_f64; 3];
        let mut found = false;
        for _ in 0..32 {
            if cur == 0 {
                found = true;
                break;
            }
            let step_slice = slices
                .iter()
                .find(|s| s.target == cur && s.covers(et))
                .and_then(|s| s.state(et).map(|state| (state, s.center)));
            let Some((state, center)) = step_slice else {
                break;
            };
            for axis in 0..3 {
                total[axis] += state[axis];
            }
            cur = center;
        }
        if !found || cur != 0 {
            uncovered += 1;
            jd += step;
            continue;
        }
        let Some(reference) = reference else {
            uncovered += 1;
            jd += step;
            continue;
        };
        let dx = total[0] - reference[0];
        let dy = total[1] - reference[1];
        let dz = total[2] - reference[2];
        let diff = (dx * dx + dy * dy + dz * dz).sqrt() * 1000.0;
        if diff > worst {
            worst = diff;
        }
        sum += diff;
        epochs += 1;
        jd += step;
    }

    println!(
        "spk_slice: target {target} — {copied} segments copied ({unsupported} types not copied), {epochs} epochs compared, {uncovered} uncovered"
    );
    if epochs > 0 {
        println!(
            "spk_slice: |copied words − kernel reader| max {worst:.6} m, mean {:.6} m",
            sum / epochs as f64
        );
    }
}
