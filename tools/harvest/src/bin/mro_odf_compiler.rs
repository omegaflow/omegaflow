use omegaflow::archivar::{LeapSeconds, embedded_lsk, fetch_raw_bytes, http_code};
use omegaflow::odf::{self, OdfAsset};

const BASE: &str = "https://pds-geosciences.wustl.edu/mro/mro-m-rss-1-magr-v1/mrors_0xxx/odf/";
const WORKERS: usize = 1 << 3;

fn fetch_listing(dir: &str) -> Option<Vec<u8>> {
    match http_code(dir, &[]) {
        Some(code) if (200..300).contains(&code) => fetch_raw_bytes(dir),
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

fn files_of() -> Vec<String> {
    let Some(bytes) = fetch_listing(BASE) else {
        eprintln!("odf dir listing fetch void ({BASE})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("odf dir listing not utf8");
        return Vec::new();
    };
    let low = text.to_ascii_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut from = 0usize;
    while let Some(p) = low[from..].find("href=\"") {
        let start = from + p + 6;
        let Some(end) = low[start..].find('"') else {
            break;
        };
        let name = &text[start..start + end];
        if name.to_ascii_lowercase().ends_with(".odf") {
            out.push(name.rsplit('/').next().unwrap_or("").to_string());
        }
        from = start + end;
    }
    out.sort();
    out.dedup();
    out
}

fn harvest(url: &str, lsk: &LeapSeconds) -> (Vec<[f64; 9]>, Vec<Option<i64>>, odf::OdfMergeCensus) {
    let Some(bytes) = fetch_raw_bytes(url) else {
        eprintln!("{url}: fetch void");
        return (Vec::new(), Vec::new(), odf::OdfMergeCensus::default());
    };
    let ((rows, bands), census) = odf::merge_odf_asset_sources(OdfAsset::Mro, &[&bytes], lsk);
    eprintln!(
        "{url}: {} orbit records, {} kept ({} discarded)",
        census.parsed, census.kept, census.skipped
    );
    (rows, bands, census)
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let rels = files_of();
    eprintln!("mro-m-rss-1-magr-v1/mrors_0xxx/odf: {} files", rels.len());
    let urls: Vec<String> = rels.iter().map(|rel| format!("{BASE}{rel}")).collect();

    let mut merged: Vec<[f64; 9]> = Vec::new();
    let mut uplink_bands: Vec<Option<i64>> = Vec::new();
    let mut census = odf::OdfMergeCensus::default();
    let lsk = &lsk;
    for chunk in urls.chunks(WORKERS) {
        let results: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|url| s.spawn(move || harvest(url, lsk)))
                .collect();
            handles
                .into_iter()
                .map(|h| match h.join() {
                    Ok(rows) => rows,
                    Err(_) => {
                        eprintln!("a harvest worker stayed unjoined");
                        (Vec::new(), Vec::new(), odf::OdfMergeCensus::default())
                    }
                })
                .collect()
        });
        for (rows, bands, part) in results {
            merged.extend(rows);
            uplink_bands.extend(bands);
            census.sources += part.sources;
            census.parsed += part.parsed;
            census.kept += part.kept;
            census.skipped += part.skipped;
        }
    }
    if merged.is_empty() {
        eprintln!("no MRO ODF orbit samples — the series stays unwritten (0 honored)");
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
        "mro_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
