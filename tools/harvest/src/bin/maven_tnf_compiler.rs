use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf;

const BASE: &str = "https://pds-ppi.igpp.ucla.edu/data/maven-rose-raw/data/tnf/";
const COLLECTION: &str = "https://pds-ppi.igpp.ucla.edu/data/maven-rose-raw/data/tnf/collection_maven_rose_raw_data_l0_tnf_1.33.csv";

fn products(text: &str) -> Vec<(String, String, String)> {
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
        let month = local[base + 4..base + 6].to_string();
        let mut name = String::with_capacity(local.len() + 8);
        name.push_str(&local[..base + 8]);
        name.push('T');
        name.push_str(&local[base + 9..]);
        name.push_str("_v01_r00.dat");
        out.push((name, year, month));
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
        eprintln!("maven tnf collection fetch void ({COLLECTION})");
        return;
    };
    let Ok(text) = std::str::from_utf8(&csv) else {
        eprintln!("maven tnf collection not utf8");
        return;
    };
    let prods = products(text);
    eprintln!("maven tnf collection: {} products", prods.len());
    let mut paired: Vec<([f64; 9], Option<i64>)> = Vec::new();
    let mut census = odf::TnfMergeCensus::default();
    for (name, year, month) in &prods {
        let url = format!("{BASE}{year}/{month}/{name}");
        let Some(bytes) = fetch_raw_bytes(&url) else {
            eprintln!("{name}: fetch void ({url})");
            continue;
        };
        let ((recs, rec_bands), part) = odf::merge_tnf_sources(&[&bytes], &lsk, |_| true);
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
        eprintln!("no maven TNF samples — the series stays unwritten (0 honored)");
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
        "maven_tnf: {} raw TNF sources, {} rows, {} kept, format codes {codes:?} — raw TNF read at runtime",
        census.sources, census.parsed, census.kept
    );
}
