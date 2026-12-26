use std::collections::HashMap;

use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf::{self, OdfAsset};

const BASE: &str = "https://pds-geosciences.wustl.edu/mpf/mpf-m-rss-1-5-radiotrack-v1/";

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

fn volumes() -> Vec<String> {
    let Some(bytes) = fetch_raw_bytes(BASE) else {
        eprintln!("volume listing fetch void ({BASE})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("volume listing not utf8");
        return Vec::new();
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
        .filter(|n| n.starts_with("mprs_"))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn files_of(vol: &str) -> Vec<String> {
    let dir = format!("{BASE}{vol}/odf/");
    let Some(bytes) = fetch_raw_bytes(&dir) else {
        eprintln!("{vol}: odf listing fetch void ({dir})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{vol}: odf listing not utf8");
        return Vec::new();
    };
    let mut out: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.to_ascii_lowercase().ends_with(".odf"))
        .map(|h| h.rsplit('/').next().unwrap_or("").to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let mut merged: Vec<[f64; 9]> = Vec::new();
    let mut uplink_bands: Vec<Option<i64>> = Vec::new();
    let mut census = odf::OdfMergeCensus::default();
    let mut seen: HashMap<String, String> = HashMap::new();
    let vols = volumes();
    eprintln!("mpf-m-rss-1-5-radiotrack-v1: {} volumes", vols.len());
    for vol in vols {
        let mut kept_vol = 0usize;
        for rel in files_of(&vol) {
            let url = format!("{BASE}{vol}/odf/{rel}");
            let Some(bytes) = fetch_raw_bytes(&url) else {
                eprintln!("{vol}/{rel}: fetch void ({url})");
                continue;
            };
            let digest = sha256_hex(&bytes);
            if let Some(first) = seen.get(&digest) {
                eprintln!("{vol}/{rel}: sha256 {digest} — alias of {first} (counted once)");
                continue;
            }
            seen.insert(digest, format!("{vol}/{rel}"));
            let ((rows, bands), part) =
                odf::merge_odf_asset_sources(OdfAsset::Pathfinder, &[&bytes], &lsk);
            if part.parsed == 0 {
                eprintln!("{vol}/{rel}: parse void — {} B", bytes.len());
                continue;
            }
            eprintln!(
                "{vol}/{rel}: {} orbit records, {} kept ({} discarded)",
                part.parsed, part.kept, part.skipped
            );
            kept_vol += part.kept;
            merged.extend(rows);
            uplink_bands.extend(bands);
            census.sources += part.sources;
            census.parsed += part.parsed;
            census.kept += part.kept;
            census.skipped += part.skipped;
        }
        eprintln!("{vol}: {kept_vol} samples merged");
    }
    if merged.is_empty() {
        eprintln!("no Mars Pathfinder ODF orbit samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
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
        "pathfinder_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
