use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf::{self, OdfAsset};

const BODIES: [(&str, &str); 2] = [
    (
        "ceres",
        "https://sbnarchive.psi.edu/pds4/dawn/gravity/dawn-rss-raw-ceres/data-odf/",
    ),
    (
        "vesta",
        "https://sbnarchive.psi.edu/pds4/dawn/gravity/dawn-rss-raw-vesta/data-odf/",
    ),
];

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

fn years(base: &str) -> Vec<String> {
    let Some(bytes) = fetch_raw_bytes(base) else {
        eprintln!("year listing fetch void ({base})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("year listing not utf8 ({base})");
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
        .filter(|n| n.len() == 4 && n.chars().all(|c| c.is_ascii_digit()))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn files_of(base: &str, year: &str) -> Vec<String> {
    let dir = format!("{base}{year}/");
    let Some(bytes) = fetch_raw_bytes(&dir) else {
        eprintln!("{year}: odf listing fetch void ({dir})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{year}: odf listing not utf8 ({dir})");
        return Vec::new();
    };
    let mut out: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.to_ascii_lowercase().ends_with(".dat"))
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
    for (body, base) in BODIES {
        let yrs = years(base);
        eprintln!("{body} data-odf: {} years", yrs.len());
        let mut kept_body = 0usize;
        for year in yrs {
            let mut kept_year = 0usize;
            for rel in files_of(base, &year) {
                let url = format!("{base}{year}/{rel}");
                let Some(bytes) = fetch_raw_bytes(&url) else {
                    eprintln!("{body}/{year}/{rel}: fetch void ({url})");
                    continue;
                };
                let ((rows, bands), part) =
                    odf::merge_odf_asset_sources(OdfAsset::Dawn, &[&bytes], &lsk);
                if part.parsed == 0 {
                    eprintln!("{body}/{year}/{rel}: parse void — {} B", bytes.len());
                    continue;
                }
                eprintln!(
                    "{body}/{year}/{rel}: {} orbit records, {} kept ({} discarded)",
                    part.parsed, part.kept, part.skipped
                );
                kept_year += part.kept;
                merged.extend(rows);
                uplink_bands.extend(bands);
                census.sources += part.sources;
                census.parsed += part.parsed;
                census.kept += part.kept;
                census.skipped += part.skipped;
            }
            kept_body += kept_year;
            eprintln!("{body}/{year}: {kept_year} samples merged");
        }
        eprintln!("{body}: {kept_body} samples merged");
    }
    if merged.is_empty() {
        eprintln!("no Dawn ODF orbit samples — the series stays unwritten (0 honored)");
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
        "dawn_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
