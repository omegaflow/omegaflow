use std::collections::HashSet;

use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf::{self, OdfAsset};

const DATA: &str = "https://atmos.nmsu.edu/pdsd/archive/data/";
const CRAWL_THREADS: usize = 16;
const CRAWL_DEPTH: u32 = 6;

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

fn volumes() -> Option<Vec<String>> {
    let Some(bytes) = fetch_raw_bytes(DATA) else {
        eprintln!("rss volume listing fetch void ({DATA})");
        return None;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("rss volume listing not utf8");
        return None;
    };
    let mut out: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.ends_with('/'))
        .map(|h| {
            h.trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .filter(|n| n.starts_with("co-ss-rss-1-"))
        .collect();
    out.sort();
    out.dedup();
    Some(out)
}

fn skip_dir(dir: &str) -> bool {
    matches!(
        dir,
        "index"
            | "calib"
            | "catalog"
            | "document"
            | "errata"
            | "rsr"
            | "tlm"
            | "158"
            | "ckf"
            | "eop"
            | "ion"
            | "spk"
            | "tro"
    )
}

fn crawl_wave(urls: &[String]) -> (Vec<String>, Vec<String>, usize) {
    if urls.is_empty() {
        return (Vec::new(), Vec::new(), 0);
    }
    let threads = CRAWL_THREADS.min(urls.len());
    let chunk = urls.len().div_ceil(threads);
    let results: Vec<(Vec<String>, Vec<String>, usize)> = std::thread::scope(|s| {
        let handles: Vec<_> = urls
            .chunks(chunk)
            .map(|slice| {
                s.spawn(move || {
                    let mut dirs: Vec<String> = Vec::new();
                    let mut files: Vec<String> = Vec::new();
                    let mut failures = 0usize;
                    for url in slice {
                        let Some(bytes) = fetch_raw_bytes(url) else {
                            eprintln!("{url}: listing fetch void");
                            failures += 1;
                            continue;
                        };
                        let Ok(text) = std::str::from_utf8(&bytes) else {
                            eprintln!("{url}: listing not utf8");
                            failures += 1;
                            continue;
                        };
                        for name in hrefs(text) {
                            if name.starts_with('?') || name.starts_with('/') || name == "../" {
                                continue;
                            }
                            if name.to_ascii_lowercase().ends_with(".odf") {
                                files.push(format!("{url}{name}"));
                                continue;
                            }
                            if name.ends_with('/') {
                                let dir = name.trim_end_matches('/').to_ascii_lowercase();
                                if !skip_dir(&dir) {
                                    dirs.push(format!("{url}{name}"));
                                }
                            }
                        }
                    }
                    (dirs, files, failures)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut dirs: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut failures = 0usize;
    for (d, f, x) in results {
        dirs.extend(d);
        files.extend(f);
        failures += x;
    }
    (dirs, files, failures)
}

fn crawl_all(vols: &[String]) -> (Vec<String>, usize) {
    let mut visited: HashSet<String> = HashSet::new();
    let mut frontier: Vec<String> = Vec::new();
    for vol in vols {
        let url = format!("{DATA}{vol}/");
        if visited.insert(url.clone()) {
            frontier.push(url);
        }
    }
    let mut files: Vec<String> = Vec::new();
    let mut failures = 0usize;
    for _ in 0..=CRAWL_DEPTH {
        if frontier.is_empty() {
            break;
        }
        let (dirs, mut found, fail) = crawl_wave(&frontier);
        files.append(&mut found);
        failures += fail;
        let mut next: Vec<String> = Vec::new();
        for dir in dirs {
            if visited.insert(dir.clone()) {
                next.push(dir);
            }
        }
        frontier = next;
    }
    files.sort();
    files.dedup();
    (files, failures)
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let Some(vols) = volumes() else {
        eprintln!("rss volume listing unavailable — the series stays unwritten");
        std::process::exit(1);
    };
    eprintln!("cassini rss odf volumes: {}", vols.len());
    let (files, mut failures) = crawl_all(&vols);
    eprintln!("cassini rss odf files: {}", files.len());
    let mut merged: Vec<[f64; 9]> = Vec::new();
    let mut uplink_bands: Vec<Option<i64>> = Vec::new();
    let mut census = odf::OdfMergeCensus::default();
    for url in &files {
        let Some(bytes) = fetch_raw_bytes(url) else {
            eprintln!("{url}: fetch void");
            failures += 1;
            continue;
        };
        let ((rows, bands), part) =
            odf::merge_odf_asset_sources(OdfAsset::CassiniOdf, &[&bytes], &lsk);
        if part.parsed == 0 {
            eprintln!("{url}: parse void — {} B", bytes.len());
            failures += 1;
            continue;
        }
        eprintln!(
            "{url}: {} orbit records, {} kept ({} discarded)",
            part.parsed, part.kept, part.skipped
        );
        merged.extend(rows);
        uplink_bands.extend(bands);
        census.sources += part.sources;
        census.parsed += part.parsed;
        census.kept += part.kept;
        census.skipped += part.skipped;
    }
    if merged.is_empty() {
        if failures > 0 {
            eprintln!(
                "no Cassini ODF orbit samples — {failures} fetch/parse failures, the series stays unwritten"
            );
            std::process::exit(1);
        }
        eprintln!("no Cassini ODF orbit samples — the series stays unwritten (0 honored)");
        return;
    }
    if failures > 0 {
        eprintln!(
            "{failures} listing/fetch/parse failures — the series stays unwritten (a partial harvest is not the measurement)"
        );
        std::process::exit(1);
    }
    let mut paired: Vec<([f64; 9], Option<i64>)> = merged.into_iter().zip(uplink_bands).collect();
    paired.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let (merged, _): (Vec<[f64; 9]>, Vec<Option<i64>>) = paired.into_iter().unzip();
    let mut stations: Vec<i64> = merged.iter().map(|r| r[3] as i64).collect();
    stations.sort_unstable();
    stations.dedup();
    let mut dts: Vec<i64> = merged.iter().map(|r| r[5] as i64).collect();
    dts.sort_unstable();
    dts.dedup();
    eprintln!(
        "cassini_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
    if ci_mode && merged.is_empty() {
        std::process::exit(1);
    }
}
