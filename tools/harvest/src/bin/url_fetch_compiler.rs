use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::cdn::upload_release;
use omegaflow::inflate::gunzip;
use omegaflow::json::parse_json;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn host_of(url: &str) -> String {
    let Some(rest) = url.split("://").nth(1) else {
        return String::new();
    };
    let Some(host) = rest.split('/').next() else {
        return String::new();
    };
    match host.strip_prefix("www.") {
        Some(stripped) => stripped.to_string(),
        None => host.to_string(),
    }
}

fn valid(format: &str, bytes: &[u8]) -> bool {
    match format {
        "csv_gz" => {
            bytes.starts_with(&[0x1f, 0x8b])
                && gunzip(bytes).is_some_and(|text| !text.is_empty())
        }
        "json" => {
            let text = String::from_utf8_lossy(bytes);
            let trimmed = text.trim_start_matches('\u{feff}').trim();
            !trimmed.is_empty() && parse_json(trimmed).is_some()
        }
        "asu-tsv" => {
            let text = String::from_utf8_lossy(bytes);
            !text.trim().is_empty() && text.contains('\t')
        }
        "csv" => {
            let text = String::from_utf8_lossy(bytes);
            text.lines()
                .find(|l| !l.trim().is_empty())
                .is_some_and(|l| l.contains(',') || l.contains(';'))
        }
        "text" => !bytes.is_empty() && std::str::from_utf8(bytes).is_ok(),
        _ => false,
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "usage: url_fetch_compiler --url <url> --out <path> --format <json|csv|csv_gz|asu-tsv|text> [--ci-mode]\n\
             Fetches one concrete HTTP(S) body, validates it for the named reader and writes the raw bytes."
        );
        return;
    }
    let Some(url) = arg_value(&args, "--url") else {
        eprintln!("url_fetch: --url absent");
        std::process::exit(2);
    };
    let Some(format) = arg_value(&args, "--format") else {
        eprintln!("url_fetch: --format absent");
        std::process::exit(2);
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => "url_fetch.bin".to_string(),
    };
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let Some(bytes) = fetch_raw_bytes(&url) else {
        eprintln!("url_fetch: fetch void ({url})");
        std::process::exit(1);
    };
    if !valid(&format, &bytes) {
        eprintln!("url_fetch: body does not match format {format} ({url})");
        std::process::exit(1);
    }
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &bytes).is_err() {
        eprintln!("url_fetch: write void ({out})");
        std::process::exit(1);
    }
    eprintln!("url_fetch: {} B {format} → {out}", bytes.len());
    let netloc = host_of(&url);
    if ci_mode && (netloc.is_empty() || !upload_release(&netloc, &out)) {
        eprintln!("url_fetch: upload_release returned void ({out})");
        std::process::exit(1);
    }
}
