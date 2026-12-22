use omegaflow::archivar::fetch_raw_bytes_headers;
use omegaflow::archivar::inflate::zip_members;
use omegaflow::archivar::parquet::parse_parquet;
use omegaflow::cdn::keep_local;
use omegaflow::inflate::gunzip;
use omegaflow::json::{JsonVal, parse_json};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn arg_values(args: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < args.len() {
        if args[i] == name {
            out.push(args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

fn resolve_secret_markers(text: &str) -> Result<String, String> {
    let mut out = text.to_string();
    loop {
        let Some(start) = out.find('{') else {
            break;
        };
        let Some(rel) = out[start + 1..].find('}') else {
            return Err(format!("unclosed marker in {text}"));
        };
        let end = start + 1 + rel;
        let key = out[start + 1..end].to_string();
        let Some(value) = secret(&key) else {
            return Err(format!("secret {{{key}}} absent — pending"));
        };
        out.replace_range(start..=end, &value);
    }
    Ok(out)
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

fn date_from_days(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn secret(key: &str) -> Option<String> {
    if let Ok(value) = std::env::var(key) {
        if !value.is_empty() {
            return Some(value);
        }
    }
    let body = std::fs::read_to_string(".secrets.local").ok()?;
    for line in body.lines() {
        if let Some((k, value)) = line.split_once('=') {
            if k.trim() == key && !value.trim().is_empty() {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

fn resolve_url(url: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64);
    let mut out = url.to_string();
    if let Some(secs) = now {
        let days = secs / 86400;
        let (y, m, d) = civil_from_days(days);
        let sod = secs.rem_euclid(86400);
        let today = date_from_days(days);
        let now_iso = format!(
            "{today}T{:02}:{:02}:{:02}",
            sod / 3600,
            (sod % 3600) / 60,
            sod % 60
        );
        let yday = date_from_days(days - 1);
        let week_ago = civil_from_days(days - 7);
        let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let prev_mon = months[(m as usize + 10) % 12];
        out = out
            .replace("{today}", &today)
            .replace("{tomorrow}", &date_from_days(days + 1))
            .replace("{yesterday}", &yday)
            .replace("{yesterday_nodashes}", &yday.replace('-', ""))
            .replace("{hour_ago}", &today)
            .replace("{week_ago}", &date_from_days(days - 7))
            .replace("{week_ago_year}", &format!("{}", week_ago.0))
            .replace("{week_ago_month}", &format!("{:02}", week_ago.1))
            .replace("{week_ago_day}", &format!("{:02}", week_ago.2))
            .replace("{now}", &now_iso)
            .replace("{year}", &format!("{}", y))
            .replace("{prev_year}", &format!("{}", y - 1))
            .replace("{month}", &format!("{:02}", m))
            .replace("{day}", &format!("{:02}", d))
            .replace("{prev_Mon}", prev_mon);
    }
    loop {
        let Some(start) = out.find('{') else {
            break;
        };
        let Some(rel) = out[start + 1..].find('}') else {
            break;
        };
        let end = start + 1 + rel;
        let key = out[start + 1..end].to_string();
        let Some(value) = secret(&key) else {
            break;
        };
        out.replace_range(start..=end, &value);
    }
    out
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
        "tar_gz_yaml" => {
            bytes.starts_with(&[0x1f, 0x8b])
                && gunzip(bytes).is_some_and(|text| !text.is_empty())
        }
        "eea_aq_parquet" => parse_parquet(bytes).is_some(),
        "igra_zip" => zip_members(bytes, |_, _| {}).is_some_and(|n| n > 0),
        "json" => {
            let text = String::from_utf8_lossy(bytes);
            let trimmed = text.trim_start_matches('\u{feff}').trim();
            !trimmed.is_empty() && parse_json(trimmed).is_some()
        }
        "geojson" => {
            let text = String::from_utf8_lossy(bytes);
            let trimmed = text.trim_start_matches('\u{feff}').trim();
            matches!(parse_json(trimmed), Some(JsonVal::Obj(map)) if map.contains_key("features"))
        }
        "asu-tsv" => {
            let text = String::from_utf8_lossy(bytes);
            !text.trim().is_empty() && text.contains('\t')
        }
        "csv" => {
            let text = String::from_utf8_lossy(bytes);
            text.lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.is_empty() && !t.starts_with('#') && !t.starts_with(';')
                })
                .any(|l| {
                    l.contains(',')
                        || l.contains(';')
                        || l.split_whitespace().count() >= 2
                })
        }
        "text" => !bytes.is_empty() && std::str::from_utf8(bytes).is_ok(),
        "raw" => !bytes.is_empty(),
        _ => false,
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "usage: url_fetch_compiler --url <url> --out <path> --format <json|geojson|csv|csv_gz|asu-tsv|tar_gz_yaml|igra_zip|text> [--header 'Name: value']... [--ci-mode]\n\
             Fetches one concrete HTTP(S) body, validates it for the named reader and writes the raw bytes."
        );
        return;
    }
    let Some(raw_url) = arg_value(&args, "--url") else {
        eprintln!("url_fetch: --url absent");
        std::process::exit(2);
    };
    let url = match resolve_secret_markers(&resolve_url(&raw_url)) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("url_fetch: {msg}");
            std::process::exit(2);
        }
    };
    if url.contains('{') {
        eprintln!("url_fetch: unresolved placeholder in {url}");
        std::process::exit(2);
    }
    let Some(format) = arg_value(&args, "--format") else {
        eprintln!("url_fetch: --format absent");
        std::process::exit(2);
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => "url_fetch.bin".to_string(),
    };
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let mut headers: Vec<(String, String)> = Vec::new();
    for raw in arg_values(&args, "--header") {
        let Some((name, value)) = raw.split_once(':') else {
            eprintln!("url_fetch: --header '{raw}': colon absent");
            std::process::exit(2);
        };
        let name = name.trim();
        if name.is_empty() {
            eprintln!("url_fetch: --header '{raw}': name absent");
            std::process::exit(2);
        }
        let value = match resolve_secret_markers(value.trim()) {
            Ok(v) => v,
            Err(msg) => {
                eprintln!("url_fetch: --header {name}: {msg}");
                std::process::exit(2);
            }
        };
        headers.push((name.to_string(), value));
    }
    let Some(bytes) = fetch_raw_bytes_headers(&url, &headers) else {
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
    if ci_mode && (netloc.is_empty() || !keep_local(&netloc, &out)) {
        eprintln!("url_fetch: keep_local returned void ({out})");
        std::process::exit(1);
    }
}
