use omegaflow::archivar::fmi::{IMAGE_BASE, IMAGE_SAMPLE_RATE_S};
use omegaflow::cdn::keep_local;
use omegaflow::lsk::days_from_civil;
use std::path::PathBuf;
use std::process::Command;

const NETLOC: &str = "space.fmi.fi";
const MAX_WINDOW_MIN: i64 = 14400;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

fn download(url: &str) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .arg("-sSLf")
        .arg("--retry")
        .arg("3")
        .arg("--max-time")
        .arg("300")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        eprintln!(
            "fetch {}: {}",
            url,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out_dir = match arg_value(&args, "--out-dir") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from("data/space.fmi.fi/fmi_image_mag_nur"),
    };
    let start = match arg_value(&args, "--start") {
        Some(v) => v,
        None => {
            eprintln!(
                "--start <YYYYMMDD> required (the IMAGE archive carries no fabricated default)"
            );
            std::process::exit(1);
        }
    };
    if start.len() != 8 || !start.chars().all(|c| c.is_ascii_digit()) {
        eprintln!("--start {start} names no YYYYMMDD day");
        std::process::exit(1);
    }
    let sy: i64 = match start[0..4].parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("--start {start} names no readable year");
            std::process::exit(1);
        }
    };
    let sm: i64 = match start[4..6].parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("--start {start} names no readable month");
            std::process::exit(1);
        }
    };
    let sd: i64 = match start[6..8].parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("--start {start} names no readable day");
            std::process::exit(1);
        }
    };
    let Some(base_days) = days_from_civil(sy, sm, sd) else {
        eprintln!("--start {start} is no civil day");
        std::process::exit(1);
    };
    let days: i64 = match arg_value(&args, "--days").and_then(|v| v.parse().ok()) {
        Some(v) if v > 0 => v,
        _ => 1,
    };
    let sample_rate: f64 = match arg_value(&args, "--sample-rate") {
        Some(v) => match v.parse::<f64>() {
            Ok(x) if x > 0.0 && x.is_finite() => x,
            _ => {
                eprintln!("--sample-rate carries no positive seconds");
                std::process::exit(1);
            }
        },
        None => IMAGE_SAMPLE_RATE_S,
    };
    let stations = match arg_value(&args, "--stations") {
        Some(v) => v,
        None => "NUR".to_string(),
    };
    let format = match arg_value(&args, "--format") {
        Some(v) => v,
        None => "iaga".to_string(),
    };
    let extension = if format == "iaga" { "iaga" } else { "txt" };
    let url_arg = arg_value(&args, "--url");

    let windows: Vec<(String, String)> = match url_arg {
        Some(u) => vec![(u, format!("fmi_image_mag_{stations}.{extension}"))],
        None => {
            let mut out = Vec::new();
            let mut off = 0i64;
            while off < days {
                let chunk_days = (days - off).min(MAX_WINDOW_MIN / 1440);
                let (y, m, d) = civil_from_days(base_days + off);
                let starttime = format!("{y:04}{m:02}{d:02}");
                let length = chunk_days * 1440;
                let url = format!(
                    "{IMAGE_BASE}?starttime={starttime}&length={length}&format={format}&stations={stations}&sample_rate={sample_rate}"
                );
                let name = format!(
                    "fmi_image_mag_{stations}_{starttime}_{length}m.{extension}"
                );
                out.push((url, name));
                off += chunk_days;
            }
            out
        }
    };
    if std::fs::create_dir_all(&out_dir).is_err() {
        eprintln!("create {} returned void", out_dir.display());
        std::process::exit(1);
    }
    let mut written = 0usize;
    let mut bytes_total = 0usize;
    for (url, name) in &windows {
        let Some(bytes) = download(url) else {
            eprintln!("{url}: download void — the window stays unharvested");
            continue;
        };
        let path = out_dir.join(name);
        if std::fs::write(&path, &bytes).is_err() {
            eprintln!("write {} returned void", path.display());
            std::process::exit(1);
        }
        written += 1;
        bytes_total += bytes.len();
        if ci_mode && !keep_local(NETLOC, path.to_string_lossy().as_ref()) {
            std::process::exit(1);
        }
    }
    if written == 0 {
        eprintln!("fmi_image_mag: no raw response written (0 honored)");
        std::process::exit(1);
    }
    eprintln!(
        "{}: {written} raw response(s), {bytes_total} bytes copied verbatim",
        out_dir.display()
    );
}
