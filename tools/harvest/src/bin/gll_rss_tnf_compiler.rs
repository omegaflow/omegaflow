use std::collections::BTreeMap;

use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf;

const BASE: &str =
    "https://pds-rings.seti.org/pds4/bundles/gll.rss/gll.rss.raw/data_trk234_trknav/";
const SUFFIX: &str = "_tnf.dat";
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
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let mut files: Vec<String> = Vec::new();
    crawl(BASE, 0, &mut files);
    files.sort();
    files.dedup();
    if files.is_empty() {
        eprintln!("{BASE}: no TNF files in listing tree — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    if list_mode {
        eprintln!("{BASE}: {} TNF files", files.len());
        for name in &files {
            eprintln!("  {name}");
        }
        return;
    }
    let mut paired: Vec<([f64; 9], Option<i64>)> = Vec::new();
    let mut census = odf::TnfMergeCensus::default();
    for url in &files {
        let name = url.rsplit('/').next().unwrap_or("tnf").to_string();
        let Some(bytes) = fetch_raw_bytes(url) else {
            eprintln!("{name}: fetch void ({url})");
            continue;
        };
        let ((recs, rec_bands), part) =
            odf::merge_tnf_sources(&[&bytes], &lsk, |r| r[odf::TNF_ROW_FORMAT] == 0.0);
        if part.parsed == 0 {
            eprintln!("{name}: tnf scan void — {} B", bytes.len());
            continue;
        }
        let mut codes: BTreeMap<i64, usize> = BTreeMap::new();
        for r in &recs {
            *codes.entry(r[odf::TNF_ROW_FORMAT] as i64).or_insert(0) += 1;
        }
        eprintln!("{name}: {} TNF rows by format code: {codes:?}", part.parsed);
        paired.extend(recs.into_iter().zip(rec_bands));
        census.sources += part.sources;
        census.parsed += part.parsed;
        census.kept += part.kept;
    }
    if paired.is_empty() {
        eprintln!("no gll.rss TNF DT0 samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    paired.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let (merged, _): (Vec<[f64; 9]>, Vec<Option<i64>>) = paired.into_iter().unzip();
    eprintln!(
        "gll_rss_tnf: {} raw TNF sources, {} rows, {} DT0 samples kept (tdb {}..{}) — raw TNF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
