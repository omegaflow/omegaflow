use omegaflow::archivar::embedded_lsk;
use omegaflow::cdn::keep_local;
use omegaflow::hapi_csv::parse_iso_seconds;
use omegaflow::spectral::civil_from_days;
use omegaflow::swpc_efield::{COMP_EX, COMP_EY, parse_frame, parse_tsv, write_tsv};
use std::time::{SystemTime, UNIX_EPOCH};

const BASE: &str = "https://services.swpc.noaa.gov/json/lists/rgeojson/US-Canada-1D/";
const SUFFIX: &str = "-15-Efield-US-Canada.json";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn index_frames(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find("href=\"") {
        let tail = &rest[pos + 6..];
        let end = tail.find('"').unwrap_or(tail.len());
        let name = &tail[..end];
        if name.ends_with(SUFFIX) && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
        rest = &tail[end..];
    }
    out
}

fn filename_unix(name: &str) -> Option<f64> {
    let b = name.as_bytes();
    if b.len() < 15 || b[8] != b'T' {
        return None;
    }
    let d = name.get(0..8)?;
    let t = name.get(9..15)?;
    let iso = format!(
        "{}-{}-{}T{}:{}:{}Z",
        d.get(0..4)?,
        d.get(4..6)?,
        d.get(6..8)?,
        t.get(0..2)?,
        t.get(2..4)?,
        t.get(4..6)?
    );
    parse_iso_seconds(&iso)
}

fn iso_utc(unix: i64) -> Option<String> {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days)?;
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    ))
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let (start, stop) = match (arg_value(&args, "--start"), arg_value(&args, "--stop")) {
        (Some(s), Some(e)) => (s, e),
        (None, None) => {
            let now = match SystemTime::now().duration_since(UNIX_EPOCH) {
                Ok(d) => d.as_secs() as i64,
                Err(_) => {
                    eprintln!("system clock lies before UNIX_EPOCH");
                    std::process::exit(1);
                }
            };
            let start = match iso_utc(now.saturating_sub(12 * 3600)) {
                Some(v) => v,
                None => {
                    eprintln!("UTC start time stays unbuilt");
                    std::process::exit(1);
                }
            };
            let stop = match iso_utc(now) {
                Some(v) => v,
                None => {
                    eprintln!("UTC stop time stays unbuilt");
                    std::process::exit(1);
                }
            };
            (start, stop)
        }
        _ => {
            eprintln!("--start/--stop come as a pair");
            std::process::exit(2);
        }
    };
    let (Some(start_unix), Some(stop_unix)) = (parse_iso_seconds(&start), parse_iso_seconds(&stop))
    else {
        eprintln!("--start/--stop carry no ISO8601 time (YYYY-MM-DDTHH:MM:SSZ)");
        std::process::exit(2);
    };
    if stop_unix <= start_unix {
        eprintln!("--stop {stop} lies before --start {start}");
        std::process::exit(2);
    }
    let out = match arg_value(&args, "--out") {
        Some(o) => o,
        None => {
            eprintln!("swpc_efield_compiler needs --out <path>");
            std::process::exit(2);
        }
    };

    let Some(lsk) = embedded_lsk() else {
        eprintln!("embedded leap-second table reads void — the epoch stays unbuilt");
        std::process::exit(1);
    };
    let Some(index) = omegaflow::archivar::fetch_raw(BASE, None, &[]) else {
        eprintln!("{BASE}: index fetch void — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let index_text = &index;

    let mut rows: Vec<(f64, f64, u32)> = Vec::new();
    let mut frames = 0usize;
    for name in index_frames(index_text) {
        let Some(t_unix) = filename_unix(&name) else {
            eprintln!("{name}: filename carries no frame stamp");
            continue;
        };
        if t_unix < start_unix || t_unix > stop_unix {
            continue;
        }
        let Some(tdb) = lsk.unix_to_tdb(t_unix) else {
            eprintln!("{name}: unix {t_unix} lies outside the leap-second table");
            continue;
        };
        let url = format!("{BASE}{name}");
        let Some(body) = omegaflow::archivar::fetch_raw(&url, None, &[]) else {
            eprintln!("{name}: fetch void — the frame stays unharvested");
            continue;
        };
        let Some((ex, ey)) = parse_frame(body.as_bytes()) else {
            eprintln!("{name}: frame carries no measurable field (0 honored)");
            continue;
        };
        if let Some(v) = ex {
            rows.push((tdb, v, COMP_EX));
        }
        if let Some(v) = ey {
            rows.push((tdb, v, COMP_EY));
        }
        frames += 1;
        eprintln!(
            "{name}: Ex {} / Ey {}",
            ex.map_or(String::from("-"), |v| v.to_string()),
            ey.map_or(String::from("-"), |v| v.to_string())
        );
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    eprintln!(
        "SWPC E-field {start} .. {stop}: {frames} frames, {} rows",
        rows.len()
    );
    if rows.is_empty() {
        eprintln!("no records — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let bytes = match write_tsv(&rows) {
        Some(t) => t,
        None => {
            eprintln!("{out}: TSV write returned void");
            std::process::exit(1);
        }
    };
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &bytes).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    match parse_tsv(bytes.as_bytes()) {
        Some(parsed) => {
            eprintln!(
                "{out}: {} rows, roundtrip parses ({} B)",
                parsed.len(),
                bytes.len()
            );
        }
        None => {
            eprintln!("{out}: roundtrip parse void");
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local("services.swpc.noaa.gov", &out) {
        std::process::exit(1);
    }
}
