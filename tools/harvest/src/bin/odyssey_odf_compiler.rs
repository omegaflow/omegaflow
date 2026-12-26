use omegaflow::archivar::{LeapSeconds, embedded_lsk, fetch_raw_bytes, http_code};
use omegaflow::odf::{self, OdfAsset};
use std::sync::atomic::{AtomicUsize, Ordering};

const BASE: &str = "https://pds-geosciences.wustl.edu/ody/ody-m-rss-1-raw-v1/";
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

fn volumes() -> Vec<String> {
    let Some(bytes) = fetch_listing(BASE) else {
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
        .filter(|n| n.starts_with("odrs_"))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn files_of(vol: &str) -> Vec<String> {
    let dir = format!("{BASE}{vol}/odf/");
    let Some(bytes) = fetch_listing(&dir) else {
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

fn files_by_volume(vols: &[String]) -> Vec<(String, String)> {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(WORKERS);
        for _ in 0..WORKERS {
            let next = &next;
            handles.push(s.spawn(move || {
                let mut found: Vec<(String, String)> = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(vol) = vols.get(i) else {
                        break;
                    };
                    found.extend(files_of(vol).into_iter().map(|rel| (vol.clone(), rel)));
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
    let ((rows, bands), census) = odf::merge_odf_asset_sources(OdfAsset::Odyssey, &[&bytes], lsk);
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
    let vols = volumes();
    eprintln!("ody-m-rss-1-raw-v1: {} volumes", vols.len());
    let files = files_by_volume(&vols);
    let urls: Vec<String> = files
        .iter()
        .map(|(vol, rel)| format!("{BASE}{vol}/odf/{rel}"))
        .collect();
    eprintln!("ody-m-rss-1-raw-v1: {} odf files", urls.len());

    let next = AtomicUsize::new(0);
    let (merged, uplink_bands, census) = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(WORKERS);
        let urls = &urls;
        let lsk = &lsk;
        for _ in 0..WORKERS {
            let next = &next;
            handles.push(s.spawn(move || {
                let mut rows: Vec<[f64; 9]> = Vec::new();
                let mut bands: Vec<Option<i64>> = Vec::new();
                let mut census = odf::OdfMergeCensus::default();
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(url) = urls.get(i) else {
                        break;
                    };
                    let (mut found, mut found_bands, part) = harvest(url, lsk);
                    rows.append(&mut found);
                    bands.append(&mut found_bands);
                    census.sources += part.sources;
                    census.parsed += part.parsed;
                    census.kept += part.kept;
                    census.skipped += part.skipped;
                }
                (rows, bands, census)
            }));
        }
        let mut merged: Vec<[f64; 9]> = Vec::new();
        let mut bands: Vec<Option<i64>> = Vec::new();
        let mut census = odf::OdfMergeCensus::default();
        for h in handles {
            match h.join() {
                Ok((mut rows, mut found_bands, part)) => {
                    merged.append(&mut rows);
                    bands.append(&mut found_bands);
                    census.sources += part.sources;
                    census.parsed += part.parsed;
                    census.kept += part.kept;
                    census.skipped += part.skipped;
                }
                Err(_) => eprintln!("a harvest worker stayed unjoined"),
            }
        }
        (merged, bands, census)
    });
    if merged.is_empty() {
        eprintln!("no Mars Odyssey ODF orbit samples — the series stays unwritten (0 honored)");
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
        "odyssey_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
