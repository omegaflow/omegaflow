use std::collections::BTreeMap;

use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf;

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bytes = match arg_value(&args, "--input") {
        Some(path) => match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("read {path} returned void: {e}");
                std::process::exit(1);
            }
        },
        None => match arg_value(&args, "--url") {
            Some(url) => match fetch_raw_bytes(&url) {
                Some(b) => b,
                None => {
                    eprintln!("{url}: fetch void");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("--input <path.tnf> or --url <url> required");
                std::process::exit(1);
            }
        },
    };
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let (rows, _) = match odf::tnf_rows_bands(&bytes, &lsk) {
        Some(r) => r,
        None => {
            eprintln!("TNF SFDU scan void — the series stays unwritten (0 honored)");
            std::process::exit(1);
        }
    };
    if rows.is_empty() {
        eprintln!("no TNF rows decoded — the series stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let mut codes: BTreeMap<i64, usize> = BTreeMap::new();
    for r in &rows {
        *codes.entry(r[odf::TNF_ROW_FORMAT] as i64).or_insert(0) += 1;
    }
    eprintln!(
        "{} raw TNF rows by format code: {codes:?} (tdb {}..{}) — raw TNF read at runtime",
        rows.len(),
        rows[0][odf::TNF_ROW_TDB],
        rows[rows.len() - 1][odf::TNF_ROW_TDB]
    );
}
