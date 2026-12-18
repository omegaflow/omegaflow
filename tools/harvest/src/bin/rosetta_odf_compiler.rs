use omegaflow::archivar::fetch_raw_bytes_headers;
use omegaflow::archivar::http_code;
use omegaflow::archivar::ifms_agc::{parse_ifms_agc, parse_series, write_series};
use omegaflow::cdn::keep_local;
use omegaflow::odf;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const BASE: &str = "https://archives.esac.esa.int/psa/ftp/INTERNATIONAL-ROSETTA-MISSION/RSI/";
const ODF_DIR: &str = "DATA/LEVEL1A/CLOSED_LOOP/IFMS/";
const ODF_SUBDIRS: &[&str] = &["AG1", "AG2", "DP1", "DP2"];
const WORKERS: usize = 1 << 3;
const PREFIX: &str = "rosetta_odf";
const RECORD_BYTES: usize = 24;

fn secrets_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(p) = std::env::var("OMEGAFLOW_SECRETS_FILE") {
        if !p.trim().is_empty() {
            paths.push(PathBuf::from(p));
        }
    }
    paths.push(PathBuf::from(".secrets.local"));
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            paths.push(std::path::Path::new(&home).join(".config/omegaflow/secrets.local"));
        }
    }
    paths
}

fn secret(name: &str) -> Option<String> {
    if let Ok(value) = std::env::var(name) {
        let value = value.trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    for path in secrets_paths() {
        let Ok(body) = std::fs::read_to_string(path) else {
            continue;
        };
        for line in body.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() == name && !value.trim().is_empty() {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

fn b64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn auth_headers() -> Vec<(String, String)> {
    if let Some(auth) = secret("COSMOS_BASIC_AUTH") {
        return vec![("Authorization".to_string(), format!("Basic {auth}"))];
    }
    if let (Some(user), Some(pass)) = (secret("COSMOS_USER"), secret("COSMOS_PASS")) {
        let token = b64_encode(format!("{user}:{pass}").as_bytes());
        return vec![("Authorization".to_string(), format!("Basic {token}"))];
    }
    Vec::new()
}

fn fetch_listing(dir: &str, headers: &[(String, String)]) -> Option<Vec<u8>> {
    match http_code(dir, headers) {
        Some(code) if (200..300).contains(&code) => fetch_raw_bytes_headers(dir, headers),
        Some(code) => {
            eprintln!("{dir}: http {code} — no listing");
            None
        }
        None => {
            eprintln!("{dir}: unreachable — no listing");
            None
        }
    }
}

fn hrefs(text: &str) -> Vec<String> {
    let low = text.to_ascii_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut from = 0usize;
    while let Some(p) = low[from..].find("href=\"") {
        let start = from + p + 6;
        let Some(end) = low[start..].find('"') else {
            break;
        };
        out.push(text[start..start + end].to_string());
        from = start + end;
    }
    out
}

fn name_of(href: &str) -> String {
    href.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

fn bundles(headers: &[(String, String)]) -> Vec<String> {
    let Some(bytes) = fetch_listing(BASE, headers) else {
        eprintln!("bundle listing fetch void ({BASE})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("bundle listing not utf8");
        return Vec::new();
    };
    let mut out: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.ends_with('/'))
        .map(|h| name_of(&h))
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            l.starts_with("ro-") && l.contains("-rsi-")
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

fn files_of(bundle: &str, sub: &str, headers: &[(String, String)]) -> Vec<String> {
    let dir = format!("{BASE}{bundle}/{ODF_DIR}{sub}/");
    let Some(bytes) = fetch_listing(&dir, headers) else {
        eprintln!("{bundle}/{sub}: odf listing fetch void ({dir})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{bundle}/{sub}: odf listing not utf8");
        return Vec::new();
    };
    let mut rels: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.to_ascii_lowercase().ends_with(".raw"))
        .map(|h| format!("{sub}/{}", name_of(&h)))
        .collect();
    rels.sort();
    rels.dedup();
    rels
}

fn files_by_bundle(
    bundles: &[String],
    headers: &[(String, String)],
) -> Vec<(String, String)> {
    let mut work: Vec<(usize, &str)> = Vec::new();
    for (bi, _) in bundles.iter().enumerate() {
        for sub in ODF_SUBDIRS {
            work.push((bi, sub));
        }
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(WORKERS);
        for _ in 0..WORKERS {
            let next = &next;
            let work = &work;
            let headers = &headers;
            handles.push(s.spawn(move || {
                let mut found: Vec<(String, String)> = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&(bi, sub)) = work.get(i) else {
                        break;
                    };
                    let bundle = &bundles[bi];
                    found.extend(
                        files_of(bundle, sub, headers)
                            .into_iter()
                            .map(|rel| (bundle.clone(), rel)),
                    );
                }
                found
            }));
        }
        let mut all: Vec<(String, String)> = Vec::new();
        for h in handles {
            match h.join() {
                Ok(mut found) => all.append(&mut found),
                Err(_) => eprintln!("a listing worker stayed unjoined"),
            }
        }
        all.sort();
        all.dedup();
        all
    })
}

fn harvest(url: &str, headers: &[(String, String)]) -> Vec<(f64, f64, f64)> {
    let Some(bytes) = fetch_raw_bytes_headers(url, headers) else {
        eprintln!("{url}: fetch void");
        return Vec::new();
    };
    let Some(file) = parse_ifms_agc(&bytes) else {
        eprintln!("{url}: parse void — {} B", bytes.len());
        return Vec::new();
    };
    eprintln!(
        "{url}: {} AGC samples ({} header fields)",
        file.samples.len(),
        file.fields.len()
    );
    file.samples
        .iter()
        .map(|s| (s.unix_time, s.carrier_level_dbm, s.polar_angle_cycles))
        .collect()
}

fn harvest_all(
    urls: &[String],
    headers: &[(String, String)],
) -> Vec<(f64, f64, f64)> {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(WORKERS);
        for _ in 0..WORKERS {
            let next = &next;
            let headers = &headers;
            handles.push(s.spawn(move || {
                let mut rows: Vec<(f64, f64, f64)> = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(url) = urls.get(i) else {
                        break;
                    };
                    rows.extend(harvest(url, headers));
                }
                rows
            }));
        }
        let mut merged: Vec<(f64, f64, f64)> = Vec::new();
        for h in handles {
            match h.join() {
                Ok(mut rows) => merged.append(&mut rows),
                Err(_) => eprintln!("a harvest worker stayed unjoined"),
            }
        }
        merged
    })
}

fn flush_shard(rows: &[(f64, f64, f64)], names: &mut Vec<String>, paths: &mut Vec<String>) {
    let t_lo = rows[0].0;
    let t_hi = rows[rows.len() - 1].0;
    let mut name = odf::podf_shard_name(PREFIX, t_lo, t_hi);
    if names.contains(&name) {
        name = odf::podf_shard_name_ord(PREFIX, t_lo, t_hi, names.len());
    }
    let bin = write_series(rows);
    assert!(bin.len() <= odf::PODF_SHARD_BUDGET);
    let parsed = match parse_series(&bin) {
        Some(p) => p,
        None => {
            eprintln!("{name}: roundtrip parse void — the series stays unverified");
            std::process::exit(1);
        }
    };
    let (d0, d1) = match (parsed.first(), parsed.last()) {
        (Some(a), Some(b)) => (a.0, b.0),
        _ => {
            eprintln!("{name}: roundtrip parse empty — the series stays unverified");
            std::process::exit(1);
        }
    };
    eprintln!(
        "{name}: {} AGC samples (unix {d0}..{d1}), {} B — roundtrip parses",
        parsed.len(),
        bin.len()
    );
    let path = format!("sources/archives.esac.esa.int/{name}");
    if std::fs::write(&path, &bin).is_err() {
        eprintln!("write {path} void");
        std::process::exit(1);
    }
    names.push(name);
    paths.push(path);
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let headers = auth_headers();
    if headers.is_empty() {
        eprintln!("pending — COSMOS_USER/COSMOS_PASS absent (ESA PSA requires Basic auth)");
        return;
    }
    let bundles = bundles(&headers);
    eprintln!(
        "INTERNATIONAL-ROSETTA-MISSION/RSI: {} bundles",
        bundles.len()
    );
    let files = files_by_bundle(&bundles, &headers);
    let urls: Vec<String> = files
        .iter()
        .map(|(bundle, rel)| format!("{BASE}{bundle}/{ODF_DIR}{rel}"))
        .collect();
    eprintln!("INTERNATIONAL-ROSETTA-MISSION/RSI: {} files", urls.len());
    let mut merged = harvest_all(&urls, &headers);
    if merged.is_empty() {
        eprintln!("no Rosetta RSI IFMS AGC samples — the series stays unwritten (0 honored)");
        return;
    }
    merged.sort_by(|a, b| a.0.total_cmp(&b.0));

    let shard_records = (odf::PODF_SHARD_BUDGET - 8) / RECORD_BYTES;
    let mut names: Vec<String> = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    for chunk in merged.chunks(shard_records) {
        flush_shard(chunk, &mut names, &mut paths);
    }

    if names.len() == 1 {
        let single = format!("sources/archives.esac.esa.int/{PREFIX}.bin");
        if std::fs::rename(&paths[0], &single).is_err() {
            eprintln!("rename {} -> {single} void", paths[0]);
            std::process::exit(1);
        }
        paths[0] = single;
        if ci_mode && !keep_local("archives.esac.esa.int", &paths[0]) {
            std::process::exit(1);
        }
        return;
    }

    for name in &names {
        println!(
            "url local/archives.esac.esa.int/{name}"
        );
        println!("format {PREFIX}");
        println!("ttl 604800");
        println!(
            "field carrier_level_dbm {PREFIX}_carrier_level_dbm inverse-square em dbm 604800 0.0 0.0"
        );
        println!(
            "field polar_angle_cycles {PREFIX}_polar_angle_cycles inverse-square em cycle 604800 0.0 0.0"
        );
        println!();
    }

    if ci_mode {
        for path in &paths {
            if !keep_local("archives.esac.esa.int", path) {
                std::process::exit(1);
            }
        }
    }
}
