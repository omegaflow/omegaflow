use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf;

const DATA: &str = "https://atmos.nmsu.edu/pdsd/archive/data/";
const VOLUME_CODES: [&str; 8] = [
    "sroc", "enoc", "hygr", "tocc", "tbis", "iagr", "rhgr", "gwe",
];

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

fn volumes() -> Vec<String> {
    let Some(bytes) = fetch_raw_bytes(DATA) else {
        eprintln!("rss volume listing fetch void ({DATA})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("rss volume listing not utf8");
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in listing_names(text) {
        let Some(stem) = name.strip_suffix('/') else {
            continue;
        };
        let Some(code) = stem.strip_prefix("co-s-rss-1-") else {
            continue;
        };
        if VOLUME_CODES.iter().any(|c| code.starts_with(c)) {
            out.push(name.clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn crawl(url: &str, depth: u32, files: &mut Vec<String>) {
    if depth > 6 {
        return;
    }
    let Some(bytes) = fetch_raw_bytes(url) else {
        return;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return;
    };
    for name in listing_names(text) {
        if name.starts_with('?') || name.starts_with('/') || name == "../" {
            continue;
        }
        if name.ends_with(".tnf") {
            files.push(format!("{url}{name}"));
            continue;
        }
        if name.ends_with('/') {
            let dir = name.trim_end_matches('/').to_ascii_lowercase();
            if matches!(
                dir.as_str(),
                "index" | "calib" | "catalog" | "document" | "errata"
            ) {
                continue;
            }
            crawl(&format!("{url}{name}"), depth + 1, files);
        }
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let vols = volumes();
    eprintln!("cassini rss tnf volumes: {}", vols.len());
    let mut files: Vec<String> = Vec::new();
    for vol in &vols {
        crawl(&format!("{DATA}{vol}"), 0, &mut files);
    }
    files.sort();
    files.dedup();
    eprintln!("cassini rss tnf files: {}", files.len());
    let mut paired: Vec<([f64; 9], Option<i64>)> = Vec::new();
    let mut census = odf::TnfMergeCensus::default();
    for url in &files {
        let Some(bytes) = fetch_raw_bytes(url) else {
            eprintln!("{url}: fetch void");
            continue;
        };
        let ((recs, rec_bands), part) =
            odf::merge_tnf_sources(&[&bytes], &lsk, |r| r[odf::TNF_ROW_FORMAT] == 0.0);
        if part.parsed == 0 {
            eprintln!("{url}: tnf scan void — {} B", bytes.len());
            continue;
        }
        paired.extend(recs.into_iter().zip(rec_bands));
        census.sources += part.sources;
        census.parsed += part.parsed;
        census.kept += part.kept;
    }
    if paired.is_empty() {
        eprintln!("no cassini TNF DT0 samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    paired.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let (merged, _): (Vec<[f64; 9]>, Vec<Option<i64>>) = paired.into_iter().unzip();
    eprintln!(
        "cassini_tnf: {} raw TNF sources, {} rows parsed, {} DT0 samples kept (tdb {}..{}) — raw TNF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
