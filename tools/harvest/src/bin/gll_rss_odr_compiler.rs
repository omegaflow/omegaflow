use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;
use omegaflow::galileo_odr::{header, record_stride};

const BASE: &str =
    "https://pds-rings.seti.org/pds4/bundles/gll.rss/gll.rss.raw/data_rsc_11_11_odr/";
const NETLOC: &str = "pds-rings.seti.org";
const PREFIX: &str = "gll_rss_odr";
const FORMAT: &str = "galileo_odr";
const DIR: &str = "data/pds-rings.seti.org";
const MANIFEST: &str = "gll_rss_odr.manifest";
const SUFFIX: &str = "_odr.dat";
const MAX_DEPTH: u32 = 3;

fn listing_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in text.split("href=\"") {
        let Some(end) = token.find('"') else {
            continue;
        };
        out.push(token[..end].to_string());
    }
    out
}

fn crawl(url: &str, depth: u32, files: &mut Vec<String>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Some(bytes) = fetch_raw_bytes(url) else {
        eprintln!("{url}: listing fetch void");
        return;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{url}: listing not utf8");
        return;
    };
    for name in listing_names(text) {
        if name.starts_with('?') || name.starts_with('/') || name == "../" {
            continue;
        }
        if name.ends_with(SUFFIX) {
            files.push(format!("{url}{name}"));
            continue;
        }
        if name.ends_with('/') {
            crawl(&format!("{url}{name}"), depth + 1, files);
        }
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let list_mode = args.iter().any(|a| a == "--list");
    let files_limit: usize = args
        .windows(2)
        .find(|w| w[0] == "--files")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(usize::MAX);
    let mut files: Vec<String> = Vec::new();
    crawl(BASE, 0, &mut files);
    files.sort();
    files.dedup();
    if files.is_empty() {
        eprintln!("{BASE}: no ODR files in listing tree (0 honored)");
        return;
    }
    if list_mode {
        eprintln!("{BASE}: {} ODR files", files.len());
        for name in &files {
            eprintln!("  {name}");
        }
        return;
    }
    if std::fs::create_dir_all(DIR).is_err() {
        eprintln!("create {DIR} void");
        std::process::exit(1);
    }
    let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut manifest = String::new();
    let mut written = 0usize;
    for url in files.iter().take(files_limit) {
        let name = url.rsplit('/').next().unwrap_or("odr").to_string();
        let Some(bytes) = fetch_raw_bytes(url) else {
            eprintln!("{name}: fetch void ({url})");
            continue;
        };
        let digest = sha256_hex(&bytes);
        if let Some(first) = seen.get(&digest) {
            eprintln!("{name}: sha256 {digest} — alias of {first}");
            continue;
        }
        let Some(stride) = record_stride(&bytes) else {
            eprintln!("{name}: ODR gate void — {} B", bytes.len());
            continue;
        };
        if bytes.len() < stride {
            eprintln!("{name}: ODR gate void — {} B", bytes.len());
            continue;
        }
        let Some(h) = header(&bytes) else {
            continue;
        };
        if h.sample_rate == 0 {
            continue;
        }
        seen.insert(digest.clone(), name.clone());
        let path = format!("{DIR}/{PREFIX}_{name}.odr");
        if std::fs::write(&path, &bytes).is_err() {
            eprintln!("write {path} void");
            std::process::exit(1);
        }
        if ci_mode {
            if !keep_local(NETLOC, &path) {
                std::process::exit(1);
            }
            if std::fs::remove_file(&path).is_err() {
                eprintln!("{path}: local copy stays");
            }
        }
        manifest.push_str(&format!(
            "{} {} {} {}\n",
            path.rsplit('/').next().unwrap_or(&path),
            digest,
            bytes.len() / stride,
            h.sample_rate
        ));
        written += 1;
    }
    if written == 0 {
        eprintln!("no ODR files gated (0 honored)");
        return;
    }
    let manifest_path = format!("{DIR}/{MANIFEST}");
    if std::fs::write(&manifest_path, manifest.as_bytes()).is_err() {
        eprintln!("write {manifest_path} void");
        std::process::exit(1);
    }
    if ci_mode && !keep_local(NETLOC, &manifest_path) {
        std::process::exit(1);
    }
    println!("url local/{NETLOC}/{PREFIX}.manifest");
    println!("format {FORMAT}");
    println!("origin procedure: {BASE} (Live-Listing subdirectories)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_names_keep_href_targets() {
        let html = r#"<a href="a_odr.dat">a</a><a href="../">up</a>"#;
        assert_eq!(listing_names(html), vec!["a_odr.dat", "../"]);
    }

    #[test]
    fn odr_stride_reads_the_raw_header() {
        let mut bytes = vec![0u8; 2666];
        bytes[0] = 0xD2;
        bytes[4..6].copy_from_slice(&1333u16.to_be_bytes());
        bytes[158] = 0x04;
        bytes[159] = 0xE2;
        assert_eq!(record_stride(&bytes), Some(2666));
        let h = header(&bytes).unwrap();
        assert_eq!(h.sample_rate, 1250);
    }
}
