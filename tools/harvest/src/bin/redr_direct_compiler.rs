use std::fs;
use std::path::{Path, PathBuf};

use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::redr::{self, RECORD_BYTES};
use omegaflow::archivar::sha256::sha256_hex;

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn hrefs(text: &str) -> Vec<String> {
    let low = text.to_ascii_lowercase();
    let mut out = Vec::new();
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

fn odr_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|href| {
            let path = href.split(['?', '#']).next().unwrap_or(href);
            path.to_ascii_lowercase().ends_with(".odr")
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

fn resolve(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if base.starts_with("http://") || base.starts_with("https://") {
        let root = match base.rfind('/') {
            Some(at) => &base[..at + 1],
            None => base,
        };
        return format!("{root}{}", href.trim_start_matches('/'));
    }
    let Some(parent) = Path::new(base).parent() else {
        return href.to_string();
    };
    let root = parent.to_string_lossy().to_string();
    format!("{root}/{href}")
}

fn read_source(spec: &str) -> Option<Vec<u8>> {
    if spec.starts_with("http://") || spec.starts_with("https://") {
        fetch_raw_bytes(spec)
    } else {
        fs::read(spec).ok()
    }
}

fn stem_of(source: &str) -> String {
    let base = source
        .split(['?', '#'])
        .next()
        .unwrap_or(source)
        .rsplit('/')
        .next()
        .unwrap_or("redr")
        .to_string();
    if base.to_ascii_lowercase().ends_with(".odr") {
        base[..base.len() - 4].to_string()
    } else {
        base
    }
}

fn compile_records(
    bytes: &[u8],
) -> Result<(&[u8], usize, usize, u16, Option<f64>, Option<f64>), String> {
    let complete = bytes.len() / RECORD_BYTES;
    let trailing = bytes.len() % RECORD_BYTES;
    if complete == 0 {
        return Err(format!(
            "{} byte(s) — shorter than one {RECORD_BYTES}-byte REDR record (0 honored)",
            bytes.len()
        ));
    }
    let records = &bytes[..complete * RECORD_BYTES];
    let parsed =
        redr::parse(records).ok_or_else(|| format!("a record does not parse (0 honored)"))?;
    let first = parsed
        .first()
        .ok_or_else(|| "record list is empty (0 honored)".to_string())?;
    if first.header.sample_rate == 0 {
        return Err("first record carries sample_rate 0 (0 honored)".to_string());
    }
    let year = if first.header.year >= 70 {
        1900 + first.header.year as u16
    } else {
        2000 + first.header.year as u16
    };
    let first_time = record_time(&parsed[0]);
    let last_time = record_time(&parsed[parsed.len() - 1]);
    Ok((records, complete, trailing, year, first_time, last_time))
}

fn record_time(record: &redr::RedrRecord) -> Option<f64> {
    let h = record.header;
    Some(h.day as f64 * 86400.0 + h.hour as f64 * 3600.0 + h.minute as f64 * 60.0 + h.second)
}

fn opt_time(value: Option<f64>) -> String {
    match value {
        Some(v) => format!("{v:.3}"),
        None => "absent".to_string(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let index = match arg_value(&args, "--index") {
        Some(v) => v,
        None => {
            eprintln!(
                "usage: redr_direct_compiler --index <url|path> --out-dir <dir> [--limit <n>]"
            );
            std::process::exit(2);
        }
    };
    let out_dir = match arg_value(&args, "--out-dir") {
        Some(v) => v,
        None => {
            eprintln!(
                "usage: redr_direct_compiler --index <url|path> --out-dir <dir> [--limit <n>]"
            );
            std::process::exit(2);
        }
    };
    let limit = match arg_value(&args, "--limit") {
        Some(v) => match v.parse::<usize>() {
            Ok(n) if n > 0 => n,
            _ => {
                eprintln!("--limit {v}: not a positive count");
                std::process::exit(2);
            }
        },
        None => usize::MAX,
    };
    let index_bytes = match read_source(&index) {
        Some(b) => b,
        None => {
            eprintln!("{index}: index fetch void");
            std::process::exit(1);
        }
    };
    let index_text = String::from_utf8_lossy(&index_bytes);
    let names = odr_names(&index_text);
    if names.is_empty() {
        eprintln!("{index}: no .odr link in the index (0 honored)");
        std::process::exit(1);
    }
    if let Err(e) = fs::create_dir_all(&out_dir) {
        eprintln!("create {out_dir} returned void: {e}");
        std::process::exit(1);
    }
    let mut written = 0usize;
    let mut failed = 0usize;
    for name in names.iter().take(limit) {
        let source = resolve(&index, name);
        let Some(bytes) = read_source(&source) else {
            eprintln!("{source}: fetch void");
            failed += 1;
            continue;
        };
        let (records, complete, trailing, year, first_time, last_time) =
            match compile_records(&bytes) {
                Ok(v) => v,
                Err(reason) => {
                    eprintln!("{source}: {reason}");
                    failed += 1;
                    continue;
                }
            };
        let asset = format!("redr_{}.bin", stem_of(name));
        let out_path: PathBuf = Path::new(&out_dir).join(&asset);
        if let Err(e) = fs::write(&out_path, records) {
            eprintln!("write {} returned void: {e}", out_path.display());
            failed += 1;
            continue;
        }
        written += 1;
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            out_path.display(),
            asset,
            complete,
            records.len(),
            sha256_hex(records),
            year,
            opt_time(first_time),
            opt_time(last_time),
        );
        if trailing > 0 {
            eprintln!(
                "{source}: {complete} record(s) of {RECORD_BYTES} bytes kept, {trailing} trailing byte(s) dropped"
            );
        }
    }
    eprintln!(
        "{out_dir}: {written} REDR asset(s) written, {failed} source(s) without an asset (no CDN upload)"
    );
    if written == 0 {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_records(rows: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(rows * RECORD_BYTES);
        for row in 0..rows {
            let mut b = vec![0u8; RECORD_BYTES];
            b[0] = 79;
            b[1] = 0;
            b[2] = 64;
            b[3] = 16;
            b[4] = 3;
            b[5..7].copy_from_slice(&(row as u16 * 60).to_be_bytes());
            b[7] = 0;
            b[8..12].copy_from_slice(&redr::SAMPLE_RATE_HZ.to_be_bytes());
            out.extend_from_slice(&b);
        }
        out
    }

    #[test]
    fn an_index_yields_only_odr_links_sorted_and_unique() {
        let html = r#"<a href="b.odr">b</a><a href="a.ODR?x=1">a</a><a href="a.ODR?x=1">a</a><a href="x.lbl">x</a>"#;
        assert_eq!(
            odr_names(html),
            vec!["a.ODR?x=1".to_string(), "b.odr".to_string()]
        );
    }

    #[test]
    fn records_remain_raw_redr_records_and_carry_the_year() {
        let bytes = synthetic_records(3);
        let (records, complete, trailing, year, first, last) =
            compile_records(&bytes).expect("compiles");
        assert_eq!(records.len(), 3 * RECORD_BYTES);
        assert_eq!(complete, 3);
        assert_eq!(trailing, 0);
        assert_eq!(year, 1979);
        assert!(first.unwrap() < last.unwrap());
        assert!(redr::parse(records).is_some());
    }

    #[test]
    fn a_short_file_is_refused() {
        assert!(compile_records(b"short").is_err());
    }

    #[test]
    fn a_zero_rate_is_refused() {
        let mut bytes = synthetic_records(1);
        bytes[8..12].copy_from_slice(&0u32.to_be_bytes());
        assert!(compile_records(&bytes).is_err());
    }
}
