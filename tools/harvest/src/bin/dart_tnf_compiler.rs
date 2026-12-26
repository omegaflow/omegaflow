use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf;

const BASE: &str = "https://pdssbn.astro.umd.edu/holdings/pds4-dart:data_trk234-v1.0/";
const COLLECTION: &str =
    "https://pdssbn.astro.umd.edu/holdings/pds4-dart:data_trk234-v1.0/collection_data_trk234.csv";

fn products(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(lid) = line.strip_prefix("P,") else {
            continue;
        };
        let Some(main) = lid.split("::").next() else {
            continue;
        };
        let Some(local) = main.rsplit(':').next() else {
            continue;
        };
        let Some(idx) = local.find("_tnf_") else {
            continue;
        };
        let base = idx + "_tnf_".len();
        if local.len() < base + 9 || local.as_bytes()[base + 8] != b't' {
            continue;
        }
        let year = local[base..base + 4].to_string();
        let mut name = String::with_capacity(local.len() + 4);
        name.push_str(&local[..base + 8]);
        name.push('T');
        name.push_str(&local[base + 9..]);
        name.push_str(".dat");
        out.push((name, year));
    }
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
    let Some(csv) = fetch_raw_bytes(COLLECTION) else {
        eprintln!("dart tnf collection fetch void ({COLLECTION})");
        return;
    };
    let Ok(text) = std::str::from_utf8(&csv) else {
        eprintln!("dart tnf collection not utf8");
        return;
    };
    let prods = products(text);
    eprintln!("dart tnf collection: {} products", prods.len());
    let mut paired: Vec<([f64; 9], Option<i64>)> = Vec::new();
    let mut census = odf::TnfMergeCensus::default();
    for (name, year) in &prods {
        let url = format!("{BASE}{year}/{name}");
        let Some(bytes) = fetch_raw_bytes(&url) else {
            eprintln!("{name}: fetch void ({url})");
            continue;
        };
        let ((recs, rec_bands), part) =
            odf::merge_tnf_sources(&[&bytes], &lsk, |r| r[odf::TNF_ROW_FORMAT] == 0.0);
        if part.parsed == 0 {
            eprintln!("{name}: tnf scan void — {} B", bytes.len());
            continue;
        }
        paired.extend(recs.into_iter().zip(rec_bands));
        census.sources += part.sources;
        census.parsed += part.parsed;
        census.kept += part.kept;
    }
    if paired.is_empty() {
        eprintln!("no dart TNF DT0 samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    paired.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let (merged, _): (Vec<[f64; 9]>, Vec<Option<i64>>) = paired.into_iter().unzip();
    eprintln!(
        "dart_tnf: {} raw TNF sources, {} rows parsed, {} DT0 samples kept (tdb {}..{}) — raw TNF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
