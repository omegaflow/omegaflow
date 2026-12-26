use omegaflow::archivar::{LeapSeconds, embedded_lsk, fetch_raw_bytes, http_code};
use omegaflow::odf::{self, OdfAsset};
use std::sync::atomic::{AtomicUsize, Ordering};

const BASE: &str = "https://archives.esac.esa.int/psa/ftp/MARS-EXPRESS/MRS/";
const ODF_DIR: &str = "DATA/LEVEL1A/CLOSED_LOOP/DSN/ODF/";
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

fn bundles() -> Vec<String> {
    let Some(bytes) = fetch_listing(BASE) else {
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
        .filter(|n| n.to_ascii_lowercase().starts_with("mex-m-mrs-"))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn files_of(bundle: &str) -> Vec<String> {
    let dir = format!("{BASE}{bundle}/{ODF_DIR}");
    let Some(bytes) = fetch_listing(&dir) else {
        eprintln!("{bundle}: odf listing fetch void ({dir})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{bundle}: odf listing not utf8");
        return Vec::new();
    };
    let mut out: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.to_ascii_lowercase().ends_with(".dat"))
        .map(|h| name_of(&h))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn files_by_bundle(bundles: &[String]) -> Vec<(String, String)> {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(WORKERS);
        for _ in 0..WORKERS {
            let next = &next;
            handles.push(s.spawn(move || {
                let mut found: Vec<(String, String)> = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(bundle) = bundles.get(i) else {
                        break;
                    };
                    found.extend(
                        files_of(bundle)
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
        all
    })
}

fn harvest(url: &str, lsk: &LeapSeconds) -> (Vec<[f64; 9]>, Vec<Option<i64>>, odf::OdfMergeCensus) {
    let Some(bytes) = fetch_raw_bytes(url) else {
        eprintln!("{url}: fetch void");
        return (Vec::new(), Vec::new(), odf::OdfMergeCensus::default());
    };
    let ((rows, bands), census) =
        odf::merge_odf_asset_sources(OdfAsset::MarsExpress, &[&bytes], lsk);
    if census.parsed == 0 {
        eprintln!("{url}: parse void — {} B", bytes.len());
        return (Vec::new(), Vec::new(), census);
    }
    eprintln!(
        "{url}: {} orbit records, {} kept ({} discarded)",
        census.parsed, census.kept, census.skipped
    );
    (rows, bands, census)
}

fn harvest_all(
    urls: &[String],
    lsk: &LeapSeconds,
) -> (Vec<[f64; 9]>, Vec<Option<i64>>, odf::OdfMergeCensus) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(WORKERS);
        for _ in 0..WORKERS {
            let next = &next;
            handles.push(s.spawn(move || {
                let mut rows: Vec<[f64; 9]> = Vec::new();
                let mut uplink_bands: Vec<Option<i64>> = Vec::new();
                let mut census = odf::OdfMergeCensus::default();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(url) = urls.get(i) else {
                        break;
                    };
                    let (mut found, mut found_bands, part) = harvest(url, lsk);
                    rows.append(&mut found);
                    uplink_bands.append(&mut found_bands);
                    census.sources += part.sources;
                    census.parsed += part.parsed;
                    census.kept += part.kept;
                    census.skipped += part.skipped;
                }
                (rows, uplink_bands, census)
            }));
        }
        let mut merged: Vec<[f64; 9]> = Vec::new();
        let mut uplink_bands: Vec<Option<i64>> = Vec::new();
        let mut census = odf::OdfMergeCensus::default();
        for h in handles {
            match h.join() {
                Ok((mut rows, mut bands, part)) => {
                    merged.append(&mut rows);
                    uplink_bands.append(&mut bands);
                    census.sources += part.sources;
                    census.parsed += part.parsed;
                    census.kept += part.kept;
                    census.skipped += part.skipped;
                }
                Err(_) => eprintln!("a harvest worker stayed unjoined"),
            }
        }
        (merged, uplink_bands, census)
    })
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let bundles = bundles();
    eprintln!("MARS-EXPRESS/MRS: {} bundles", bundles.len());
    let files = files_by_bundle(&bundles);
    let urls: Vec<String> = files
        .iter()
        .map(|(bundle, rel)| format!("{BASE}{bundle}/{ODF_DIR}{rel}"))
        .collect();
    eprintln!("MARS-EXPRESS/MRS: {} odf files", urls.len());
    let (merged, uplink_bands, census) = harvest_all(&urls, &lsk);
    if merged.is_empty() {
        eprintln!(
            "no Mars Express MaRS ODF orbit samples — the series stays unwritten (0 honored)"
        );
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
        "mars_express_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
