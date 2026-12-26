use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf::{self, OdfAsset};

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn files_of(base: &str) -> Vec<String> {
    let Some(bytes) = fetch_raw_bytes(base) else {
        eprintln!("odf dir listing fetch void ({base})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("odf dir listing not utf8");
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for token in text.split("href=\"") {
        let Some(end) = token.find('"') else {
            continue;
        };
        let name = &token[..end];
        if name.ends_with(".ODF") {
            out.push(name.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let volume = match arg_value(&args, "--volume") {
        Some(v) => v,
        None => "jnogrv_1001".to_string(),
    };
    let base = format!("https://atmos.nmsu.edu/PDS/data/{volume}/DATA/ODF/");
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let mut merged: Vec<[f64; 9]> = Vec::new();
    let mut uplink_bands: Vec<Option<i64>> = Vec::new();
    let mut census = odf::OdfMergeCensus::default();
    let rels = files_of(&base);
    eprintln!("{volume}/DATA/ODF: {} files", rels.len());
    for rel in rels {
        let url = format!("{base}{rel}");
        let Some(bytes) = fetch_raw_bytes(&url) else {
            eprintln!("{rel}: fetch void ({url})");
            continue;
        };
        let ((rows, bands), part) =
            odf::merge_odf_asset_sources(OdfAsset::JunoOdf, &[&bytes], &lsk);
        if part.parsed == 0 {
            eprintln!("{rel}: parse void — {} B", bytes.len());
            continue;
        }
        eprintln!(
            "{rel}: {} orbit records, {} kept ({} discarded)",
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
        eprintln!("no juno ODF orbit samples — the series stays unwritten (0 honored)");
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
        "juno_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
