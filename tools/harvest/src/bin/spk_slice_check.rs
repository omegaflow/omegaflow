use std::env;
use std::fs;
use std::io::{Read, Write};

use omegaflow::archivar::bsp_reader::daf::DafFile;
use omegaflow::archivar::bsp_reader::spk::SpkFile;
use omegaflow::archivar::ephemeris::state_ssb_multi;
use omegaflow::archivar::motion::chebyshev_eval_slice;

const MAGIC: &[u8; 4] = b"EPH2";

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
    data_type: i32,
    start_et: f64,
    end_et: f64,
    words: Vec<f64>,
    record: usize,
    degree: usize,
    axes: usize,
}

impl Slice {
    fn covers(&self, et: f64) -> bool {
        self.start_et <= et && et <= self.end_et
    }

    fn state(&self, et: f64) -> Option<[f64; 3]> {
        if self.record == 0 {
            return None;
        }
        let count = self.words.len() / self.record;
        for index in 0..count {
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

fn write_bin(path: &str, slices: &[Slice]) -> bool {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(slices.len() as u32).to_le_bytes());
    for slice in slices {
        out.extend_from_slice(&slice.target.to_le_bytes());
        out.extend_from_slice(&slice.center.to_le_bytes());
        out.extend_from_slice(&slice.data_type.to_le_bytes());
        out.extend_from_slice(&slice.start_et.to_le_bytes());
        out.extend_from_slice(&slice.end_et.to_le_bytes());
        out.extend_from_slice(&(slice.degree as u32).to_le_bytes());
        out.extend_from_slice(&(slice.axes as u32).to_le_bytes());
        out.extend_from_slice(&(slice.words.len() as u32).to_le_bytes());
        for word in &slice.words {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
    let mut file = match fs::File::create(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("spk_slice: {path} schreibt nicht: {e}");
            return false;
        }
    };
    if let Err(e) = file.write_all(&out) {
        eprintln!("spk_slice: {path} schreibt nicht: {e}");
        return false;
    }
    true
}

fn read_bin(path: &str) -> Option<Vec<Slice>> {
    let mut file = fs::File::open(path).ok()?;
    let mut data = Vec::new();
    file.read_to_end(&mut data).ok()?;
    if data.len() < 12 || &data[0..4] != MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
    if version != 2 {
        return None;
    }
    let count = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
    let mut at = 12usize;
    let mut slices = Vec::with_capacity(count);
    for _ in 0..count {
        let need = 4 + 4 + 4 + 8 + 8 + 4 + 4 + 4;
        if at + need > data.len() {
            return None;
        }
        let target = i32::from_le_bytes(data[at..at + 4].try_into().ok()?);
        let center = i32::from_le_bytes(data[at + 4..at + 8].try_into().ok()?);
        let data_type = i32::from_le_bytes(data[at + 8..at + 12].try_into().ok()?);
        let start_et = f64::from_le_bytes(data[at + 12..at + 20].try_into().ok()?);
        let end_et = f64::from_le_bytes(data[at + 20..at + 28].try_into().ok()?);
        let degree = u32::from_le_bytes(data[at + 28..at + 32].try_into().ok()?) as usize;
        let axes = u32::from_le_bytes(data[at + 32..at + 36].try_into().ok()?) as usize;
        let words = u32::from_le_bytes(data[at + 36..at + 40].try_into().ok()?) as usize;
        at += need;
        if at + words * 8 > data.len() {
            return None;
        }
        let mut values = Vec::with_capacity(words);
        for i in 0..words {
            let from = at + i * 8;
            values.push(f64::from_le_bytes(data[from..from + 8].try_into().ok()?));
        }
        at += words * 8;
        slices.push(Slice {
            target,
            center,
            data_type,
            start_et,
            end_et,
            words: values,
            record: 2 + axes * (degree + 1),
            degree,
            axes,
        });
    }
    Some(slices)
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!(
            "usage: spk_slice_check --kernel <file.bsp> --target <id>\n\
             \x20 --window-start <jd> --window-years <n> --step-days <n>\n\
             \x20 [--out <file.bin>] [--read <file.bin>] [--segments] [--list]\n\
             \n\
             Copies the type 2/3 Chebyshev records out of the kernel verbatim,\n\
             evaluates the chain from copied words only and compares against the\n\
             kernel reader. --out writes the records into the EPH2 container;\n\
             --read evaluates that container instead of the fresh copy."
        );
        return;
    }

    let kernel = required(&args, "--kernel");
    let target: i32 = number(&args, "--target");
    let start_jd: f64 = number(&args, "--window-start");
    let years: f64 = number(&args, "--window-years");
    let stop_jd = start_jd + years * 365.25;
    let step: f64 = number(&args, "--step-days");

    let bytes = match fs::read(&kernel) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("spk_slice: {kernel} liest nicht: {e}");
            std::process::exit(2);
        }
    };
    let daf = match DafFile::from_data(bytes) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("spk_slice: {kernel} ist kein DAF: {e:?}");
            std::process::exit(2);
        }
    };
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

    let mut slices: Vec<Slice> = Vec::new();
    let mut unsupported = 0usize;
    for seg in spk.segments() {
        if !matches!(seg.data_type, 2 | 3) {
            unsupported += 1;
            continue;
        }
        let words = match daf.read_doubles(seg.start_addr, seg.end_addr) {
            Ok(w) => w,
            Err(_) => continue,
        };
        let size = (seg.end_addr - seg.start_addr + 1) as usize;
        let axes = if seg.data_type == 2 { 3 } else { 6 };
        let Some((record, degree)) = find_record(&words, size, axes, seg.start_et, seg.end_et) else {
            continue;
        };
        slices.push(Slice {
            target: seg.target,
            center: seg.center,
            data_type: seg.data_type,
            start_et: seg.start_et,
            end_et: seg.end_et,
            words,
            record,
            degree,
            axes,
        });
    }

    if args.iter().any(|a| a == "--list") {
        for s in &slices {
            println!(
                "target {} center {} type {} words {} degree {} start {:.1} end {:.1}",
                s.target, s.center, s.data_type, s.record, s.degree, s.start_et, s.end_et
            );
        }
        return;
    }

    if slices.is_empty() {
        eprintln!("spk_slice: no type 2/3 segment copied");
        std::process::exit(2);
    }

    if let Some(out) = arg(&args, "--out") {
        if !write_bin(&out, &slices) {
            std::process::exit(2);
        }
        println!(
            "spk_slice: {out} written — {} segments, {} words",
            slices.len(),
            slices.iter().map(|s| s.words.len()).sum::<usize>()
        );
    }

    if let Some(path) = arg(&args, "--read") {
        let Some(read) = read_bin(&path) else {
            eprintln!("spk_slice: {path} is not an EPH2 container");
            std::process::exit(2);
        };
        let same = read.len() == slices.len()
            && read
                .iter()
                .zip(slices.iter())
                .all(|(a, b)| a.words == b.words && a.target == b.target && a.center == b.center);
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
        let mut cur = target;
        let mut total = [0.0_f64; 3];
        let mut found = false;
        for _ in 0..32 {
            if cur == 0 {
                found = true;
                break;
            }
            let chosen = slices
                .iter()
                .find(|s| s.target == cur && s.covers(et))
                .and_then(|s| s.state(et).map(|state| (state, s.center)));
            let Some((state, center)) = chosen else {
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
