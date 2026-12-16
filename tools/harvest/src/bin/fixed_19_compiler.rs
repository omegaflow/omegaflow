use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::fixed_19_hist;
use omegaflow::archivar::fixed_19_met;
use omegaflow::cdn::upload_release;
use omegaflow::inflate::gunzip;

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
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn utc_year() -> Option<i64> {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs()
        / 86400;
    Some(civil_from_days(days as i64).0)
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "usage: fixed_19_compiler --url <url> --out <path> [--ci-mode]\n\
             Fetches one NDBC fixed-19 weather file (plain or gzip), validates\
             it with the fixed_19_met/fixed_19_hist readers, and writes the\
             decompressed text for the fixed_19 reader."
        );
        return;
    }
    let Some(raw_url) = arg_value(&args, "--url") else {
        eprintln!("fixed_19: --url absent");
        std::process::exit(2);
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => "ndbc_fixed_19.txt".to_string(),
    };
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let Some(year) = utc_year() else {
        eprintln!("fixed_19: system clock before UNIX_EPOCH");
        std::process::exit(1);
    };
    let url = raw_url
        .replace("{year}", &format!("{}", year))
        .replace("{prev_year}", &format!("{}", year - 1));
    let Some(bytes) = fetch_raw_bytes(&url) else {
        eprintln!("fixed_19: fetch void ({url})");
        std::process::exit(1);
    };
    let text = if bytes.starts_with(&[0x1f, 0x8b]) {
        let Some(unpacked) = gunzip(&bytes) else {
            eprintln!("fixed_19: gzip stream unreadable ({url})");
            std::process::exit(1);
        };
        unpacked
    } else {
        bytes
    };
    let Some(records) = fixed_19_met::parse_series(&text)
        .or_else(|| fixed_19_hist::parse_series(&text))
    else {
        eprintln!("fixed_19: no fixed-19 row parsed ({url})");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &text).is_err() {
        eprintln!("fixed_19: write void ({out})");
        std::process::exit(1);
    }
    eprintln!("fixed_19: {} points → {}", records.len(), out);
    if ci_mode && !upload_release("ndbc.noaa.gov", &out) {
        eprintln!("fixed_19: upload_release returned void ({out})");
        std::process::exit(1);
    }
}
