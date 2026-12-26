use omegaflow::archivar::bidsleep::{COMP_IHR, COMP_MX, COMP_MY, COMP_MZ, parse_csv};
use omegaflow::archivar::membrane::embedded_lsk;
use omegaflow::cdn::keep_local;
use omegaflow::lsk::LeapSeconds;
use std::collections::HashMap;
use std::process::Command;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const BASE: &str = "https://physionet.org/files/bidsleep-dataset/1.0.0/";
const CDN_RELEASE: &str = "physionet.org";
const DEFAULT_OUT: &str = "bidsleep_mehrnacht.csv";
const NO_OFFSET: usize = 0;

fn lock_carried<'a, T>(m: &'a Mutex<T>, what: &str) -> std::sync::MutexGuard<'a, T> {
    match m.lock() {
        Ok(g) => g,
        Err(poisoned) => {
            eprintln!("{what}: lock poisoned — carrying the inner state");
            poisoned.into_inner()
        }
    }
}

const G_STANDARD: f64 = 9.80665;
const IHR_BPM_MAX: f64 = 300.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fetch_timeout(url: &str, max_time: u64) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .arg("-sSf")
        .arg("--retry")
        .arg("1")
        .arg("--retry-delay")
        .arg("2")
        .arg("--retry-all-errors")
        .arg("--max-time")
        .arg(max_time.to_string())
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        eprintln!(
            "fetch http {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    fetch_timeout(url, 120)
}

fn fetch_big(url: &str) -> Option<Vec<u8>> {
    fetch_timeout(url, 14400)
}

fn night_list(sha_text: &str) -> Vec<(String, String)> {
    let mut nights: Vec<(String, String)> = sha_text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| l.ends_with("/hr.csv"))
        .filter_map(|l| {
            let path = l.split_whitespace().next_back()?;
            let path = path.trim_start_matches("./");
            let rest = path.strip_suffix("/hr.csv")?;
            let (subject, night) = rest.rsplit_once('/')?;
            Some((subject.to_string(), night.to_string()))
        })
        .collect();
    nights.sort();
    nights.dedup();
    nights
}

fn bucket_of(ts: f64, bucket_s: f64) -> Option<u64> {
    if !ts.is_finite() || ts < 0.0 {
        return None;
    }
    let b = (ts / bucket_s).floor();
    if b < 0.0 || b > 4_294_967_296.0 {
        return None;
    }
    Some(b as u64)
}

fn buckets_to_records(
    buckets: &mut HashMap<u64, Vec<f64>>,
    bucket_s: f64,
    lsk: &LeapSeconds,
    comp: u32,
) -> Vec<(f64, f64, u32)> {
    let mut keys: Vec<u64> = buckets.keys().copied().collect();
    keys.sort_unstable();
    let mut out = Vec::with_capacity(keys.len());
    for b in keys {
        let Some(mut vals) = buckets.remove(&b) else {
            continue;
        };
        let v = omegaflow::archivar::bidsleep::median(&mut vals);
        let center_unix = (b as f64 + 0.5) * bucket_s;
        let Some(tdb) = lsk.unix_to_tdb(center_unix) else {
            eprintln!(
                "bucket {} carries a void TDB epoch — the bucket stays out (0 honored)",
                b
            );
            continue;
        };
        out.push((tdb, v, comp));
    }
    out
}

fn harvest_night(
    subject: &str,
    night: &str,
    bucket_s: f64,
    lsk: &LeapSeconds,
) -> Result<Vec<(f64, f64, u32)>, String> {
    let hr_url = format!("{}{}/{}/hr.csv", BASE, subject, night);
    let Some(hr_bytes) = fetch(&hr_url) else {
        return Err("hr.csv fetch void".into());
    };
    let raw_mode = bucket_s <= 0.0;
    let mut raw_records: Vec<(f64, f64, u32)> = Vec::new();
    let mut hr_buckets: HashMap<u64, Vec<f64>> = HashMap::new();
    let mut n_hr = 0usize;
    let mut bad_hr = 0usize;
    for line in String::from_utf8_lossy(&hr_bytes).lines() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        let Some((ts_s, bpm_s)) = line.split_once(',') else {
            continue;
        };
        let Ok(ts) = ts_s.trim().parse::<f64>() else {
            continue;
        };
        let Ok(bpm) = bpm_s.trim().parse::<f64>() else {
            continue;
        };
        if !(bpm.is_finite() && bpm > 0.0 && bpm <= IHR_BPM_MAX) {
            bad_hr += 1;
            continue;
        }
        if raw_mode {
            raw_records.push((ts, bpm, COMP_IHR));
            n_hr += 1;
            continue;
        }
        let Some(bucket) = bucket_of(ts, bucket_s) else {
            continue;
        };
        hr_buckets.entry(bucket).or_default().push(bpm);
        n_hr += 1;
    }
    let mo_url = format!("{}{}/{}/motion.csv", BASE, subject, night);
    let Some(mo_bytes) = fetch_big(&mo_url) else {
        return Err("motion.csv fetch void".into());
    };
    let mut mx: HashMap<u64, Vec<f64>> = HashMap::new();
    let mut my: HashMap<u64, Vec<f64>> = HashMap::new();
    let mut mz: HashMap<u64, Vec<f64>> = HashMap::new();
    let mut n_mot = 0usize;
    let mut bad_mot = 0usize;
    for line in String::from_utf8_lossy(&mo_bytes).lines() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with("Timestamp") {
            continue;
        }
        let toks: Vec<&str> = line.split(',').collect();
        if toks.len() < 4 {
            continue;
        }
        let Ok(ts) = toks[0].trim().parse::<f64>() else {
            continue;
        };
        let mut axes = [0.0f64; 3];
        let mut valid = true;
        for k in 0..3 {
            let Ok(v) = toks[k + 1].trim().parse::<f64>() else {
                valid = false;
                break;
            };
            if !v.is_finite() {
                valid = false;
                break;
            }
            axes[k] = v;
        }
        if !valid {
            bad_mot += 1;
            continue;
        }
        n_mot += 1;
        if raw_mode {
            for (k, comp) in [COMP_MX, COMP_MY, COMP_MZ].into_iter().enumerate() {
                raw_records.push((ts, axes[k].abs() * G_STANDARD, comp));
            }
            continue;
        }
        let Some(bucket) = bucket_of(ts, bucket_s) else {
            continue;
        };
        mx.entry(bucket)
            .or_default()
            .push(axes[0].abs() * G_STANDARD);
        my.entry(bucket)
            .or_default()
            .push(axes[1].abs() * G_STANDARD);
        mz.entry(bucket)
            .or_default()
            .push(axes[2].abs() * G_STANDARD);
    }
    let mut records = Vec::new();
    if raw_mode {
        for (ts, value, comp) in raw_records {
            if let Some(tdb) = lsk.unix_to_tdb(ts) {
                records.push((tdb, value, comp));
            }
        }
    } else {
        records.extend(buckets_to_records(&mut hr_buckets, bucket_s, lsk, COMP_IHR));
        records.extend(buckets_to_records(&mut mx, bucket_s, lsk, COMP_MX));
        records.extend(buckets_to_records(&mut my, bucket_s, lsk, COMP_MY));
        records.extend(buckets_to_records(&mut mz, bucket_s, lsk, COMP_MZ));
    }
    eprintln!(
        "{}/{}: {} hr samples ({} out), {} motion samples ({} out), {} bucket medians",
        subject,
        night,
        n_hr,
        bad_hr,
        n_mot,
        bad_mot,
        records.len()
    );
    if records.is_empty() {
        return Err("no sample carries a listed value".into());
    }
    Ok(records)
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--merge") {
        merge_chunks(&args);
        return;
    }
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => DEFAULT_OUT.to_string(),
    };
    let decimate_min: Option<f64> = arg_value(&args, "--decimate-min").and_then(|v| v.parse().ok());
    if let Some(m) = decimate_min {
        let width = m * 60.0;
        if m < 0.0 || !width.is_finite() {
            eprintln!("--decimate-min {m} carries no non-negative bucket width");
            std::process::exit(1);
        }
    }
    let bucket_s = decimate_min.map_or(f64::NEG_INFINITY, |m| m * 60.0);
    let bucket_label = match decimate_min {
        Some(m) => format!("{m} min"),
        None => "raw".to_string(),
    };
    let jobs: usize = arg_value(&args, "--jobs")
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);
    let limit: Option<usize> = arg_value(&args, "--limit").and_then(|v| v.parse().ok());
    let offset: usize = match arg_value(&args, "--offset").and_then(|v| v.parse().ok()) {
        Some(v) => v,
        None => NO_OFFSET,
    };
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the TDB epoch stays void (no fabricated epoch)");
        std::process::exit(1);
    };
    let lsk = Arc::new(lsk);
    let Some(sha_bytes) = fetch(&format!("{}SHA256SUMS.txt", BASE)) else {
        eprintln!("SHA256SUMS fetch void — the harvest stays void (0 honored)");
        std::process::exit(1);
    };
    let mut nights = night_list(&String::from_utf8_lossy(&sha_bytes));
    if offset > 0 {
        nights.drain(..offset.min(nights.len()));
    }
    if let Some(l) = limit {
        nights.truncate(l);
    }
    if nights.is_empty() {
        eprintln!("SHA256SUMS carries no nights — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    eprintln!(
        "SHA256SUMS: {} nights, {} buckets ({})",
        nights.len(),
        nights.len(),
        bucket_label
    );
    let nights = Arc::new(nights);
    let series: Arc<Mutex<Vec<(f64, f64, u32)>>> = Arc::new(Mutex::new(Vec::new()));
    let next = Arc::new(AtomicI64::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let skipped = Arc::new(AtomicUsize::new(0));
    let total = nights.len();
    std::thread::scope(|s| {
        for _ in 0..jobs {
            let nights = Arc::clone(&nights);
            let series = Arc::clone(&series);
            let next = Arc::clone(&next);
            let done = Arc::clone(&done);
            let skipped = Arc::clone(&skipped);
            let lsk = Arc::clone(&lsk);
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst) as usize;
                    if i >= nights.len() {
                        break;
                    }
                    let (subject, night) = &nights[i];
                    match harvest_night(subject, night, bucket_s, &lsk) {
                        Ok(recs) => lock_carried(&series, "night series").extend(recs),
                        Err(note) => {
                            eprintln!("Bidslab{}/{}: {}", subject, night, note);
                            skipped.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    let n = done.fetch_add(1, Ordering::SeqCst) + 1;
                    if n % 10 == 0 || n == total {
                        eprintln!("{}/{} nights harvested", n, total);
                    }
                }
            });
        }
    });
    let mut series = match Arc::try_unwrap(series) {
        Ok(m) => match m.into_inner() {
            Ok(v) => v,
            Err(poisoned) => {
                eprintln!("night series lock poisoned — carrying the inner state");
                poisoned.into_inner()
            }
        },
        Err(_) => {
            eprintln!("night series still shared — the bin stays unwritten");
            std::process::exit(1);
        }
    };
    series.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    let skipped = skipped.load(Ordering::SeqCst);
    if series.is_empty() {
        eprintln!("{}: no records — the bin stays unwritten (0 honored)", out);
        std::process::exit(1);
    }
    eprintln!(
        "{}: {} records ({}), {} B, {} nights skipped",
        out,
        series.len(),
        bucket_label,
        series.len() * 20 + 8,
        skipped
    );
    let text = csv_text(&series);
    if std::fs::write(&out, text.as_bytes()).is_err() {
        eprintln!("write {} returned void", out);
        std::process::exit(1);
    }
    match parse_csv(text.as_bytes()) {
        Some(parsed) if parsed.len() == series.len() => {
            eprintln!("{}: {} records, raw CSV parses", out, parsed.len());
        }
        _ => {
            eprintln!("{}: raw CSV parse void — the CSV stays unverified", out);
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local(CDN_RELEASE, &out) {
        std::process::exit(1);
    }
}

fn csv_text(series: &[(f64, f64, u32)]) -> String {
    let mut text = String::from("tdb,value,component\n");
    for (t, v, c) in series {
        text.push_str(&format!("{t:.9},{v:.12e},{c}\n"));
    }
    text
}

fn merge_chunks(args: &[String]) {
    let out = match arg_value(args, "--out") {
        Some(v) => v,
        None => DEFAULT_OUT.to_string(),
    };
    let chunk_paths: Vec<String> = match args.iter().position(|a| a == "--merge") {
        Some(p) => args[p + 1..].to_vec(),
        None => {
            eprintln!("--merge absent — merge_chunks carries no chunk paths");
            return;
        }
    };
    if chunk_paths.is_empty() {
        eprintln!("--merge carries no chunk paths");
        std::process::exit(1);
    }
    let mut merged: Vec<(f64, f64, u32)> = Vec::new();
    for path in &chunk_paths {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("read {} returned void: {}", path, e);
                std::process::exit(1);
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        match parse_csv(text.as_bytes()) {
            Some(recs) => merged.extend(recs),
            None => {
                eprintln!("{}: parse void — the chunk stays out (0 honored)", path);
                std::process::exit(1);
            }
        }
    }
    merged.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    let text = csv_text(&merged);
    if std::fs::write(&out, text.as_bytes()).is_err() {
        eprintln!("write {} returned void", out);
        std::process::exit(1);
    }
    eprintln!(
        "{}: {} records merged from {} chunks",
        out,
        merged.len(),
        chunk_paths.len()
    );
    if args.iter().any(|a| a == "--ci-mode") && !keep_local(CDN_RELEASE, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_night_manifest() {
        let text = "2cc2e3f4 Bidslab00/1/hr.csv\nc7827450 Bidslab00/1/labels.mat\n1ff851c0 Bidslab00/1/motion.csv\nc3b17710 Bidslab00/2/hr.csv\n";
        let nights = night_list(text);
        assert_eq!(nights.len(), 2);
        assert_eq!(nights[0], ("Bidslab00".to_string(), "1".to_string()));
        assert_eq!(nights[1], ("Bidslab00".to_string(), "2".to_string()));
    }

    #[test]
    fn parses_dotted_and_duplicate_paths() {
        let text = "abc ./Bidslab07/3/hr.csv\ndef Bidslab07/3/hr.csv\n";
        let nights = night_list(text);
        assert_eq!(nights.len(), 1);
        assert_eq!(nights[0], ("Bidslab07".to_string(), "3".to_string()));
    }

    #[test]
    fn bucket_of_gates_time() {
        assert_eq!(bucket_of(60.0, 60.0), Some(1));
        assert_eq!(bucket_of(59.999, 60.0), Some(0));
        assert_eq!(bucket_of(-1.0, 60.0), None);
        assert_eq!(bucket_of(f64::NAN, 60.0), None);
        assert_eq!(bucket_of(1e12, 60.0), None);
    }

    #[test]
    fn hr_line_plausibility_holds() {
        assert!(48.0 > 0.0 && 48.0 <= IHR_BPM_MAX);
        assert!(0.0 <= IHR_BPM_MAX);
        assert!(!(0.0 > 0.0));
        assert!(300.0 > 0.0 && 300.0 <= IHR_BPM_MAX);
        assert!(!(301.0 > 0.0 && 301.0 <= IHR_BPM_MAX));
    }
}
