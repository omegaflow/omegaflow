use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf;

const BASE: &str = "https://pds-ppi.igpp.ucla.edu/data/mess-rs-raw/data-tnf/";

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

fn years() -> Vec<String> {
    let Some(bytes) = fetch_raw_bytes(BASE) else {
        eprintln!("year listing fetch void ({BASE})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("year listing not utf8");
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

fn files_of(year: &str) -> Vec<String> {
    let dir = format!("{BASE}{year}/");
    let Some(bytes) = fetch_raw_bytes(&dir) else {
        eprintln!("{year}: tnf listing fetch void ({dir})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{year}: tnf listing not utf8");
        return Vec::new();
    };
    let mut out: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.to_ascii_lowercase().ends_with("_tnf.dat"))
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
    let year_only = args
        .iter()
        .position(|a| a == "--year")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let mut paired: Vec<([f64; 9], Option<i64>)> = Vec::new();
    let mut census = odf::TnfMergeCensus::default();
    let yrs = match &year_only {
        Some(y) => vec![y.clone()],
        None => years(),
    };
    eprintln!("mess-rs-raw/data-tnf: {} years", yrs.len());
    for year in yrs {
        let files = files_of(&year);
        eprintln!("{year}: {} tnf files", files.len());
        let mut kept_year = 0usize;
        for rel in files {
            let url = format!("{BASE}{year}/{rel}");
            let Some(bytes) = fetch_raw_bytes(&url) else {
                eprintln!("{year}/{rel}: fetch void ({url})");
                continue;
            };
            let ((recs, rec_bands), part) = odf::merge_tnf_sources(&[&bytes], &lsk, |_| true);
            if part.parsed == 0 {
                eprintln!("{year}/{rel}: tnf scan void — {} B", bytes.len());
                continue;
            }
            kept_year += part.kept;
            paired.extend(recs.into_iter().zip(rec_bands));
            census.sources += part.sources;
            census.parsed += part.parsed;
            census.kept += part.kept;
        }
        eprintln!("{year}: {kept_year} samples merged");
    }
    if paired.is_empty() {
        eprintln!("no Messenger TNF samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    paired.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let (merged, _): (Vec<[f64; 9]>, Vec<Option<i64>>) = paired.into_iter().unzip();
    let mut codes: std::collections::BTreeMap<i64, usize> = std::collections::BTreeMap::new();
    for r in &merged {
        *codes.entry(r[odf::TNF_ROW_FORMAT] as i64).or_insert(0) += 1;
    }
    eprintln!(
        "messenger_tnf: {} raw TNF sources, {} rows, {} kept, format codes {codes:?} — raw TNF read at runtime",
        census.sources, census.parsed, census.kept
    );
}
