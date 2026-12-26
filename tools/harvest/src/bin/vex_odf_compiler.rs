use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::odf::{self, OdfAsset};

const BASE: &str = "https://atmos.nmsu.edu/PDS/data/";
const VOLUMES: [&str; 4] = ["VXRS_1101", "VXRS_1102", "VXRS_1103", "VXRS_1104"];
const ODF_DIR: &str = "/ODF/";

fn files_of(volume: &str) -> Vec<String> {
    let dir = format!("{BASE}{volume}{ODF_DIR}");
    let Some(bytes) = fetch_raw_bytes(&dir) else {
        eprintln!("{volume}: odf dir listing fetch void ({dir})");
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{volume}: odf dir listing not utf8");
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for token in text.split("href=\"") {
        let Some(end) = token.find('"') else {
            continue;
        };
        let name = &token[..end];
        if name.to_ascii_uppercase().ends_with(".ODF") {
            out.push(name.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn merge_bytes(
    label: &str,
    bytes: &[u8],
    lsk: &omegaflow::archivar::LeapSeconds,
    merged: &mut Vec<[f64; 9]>,
    uplink_bands: &mut Vec<Option<i64>>,
    census: &mut odf::OdfMergeCensus,
) {
    let ((rows, bands), part) = odf::merge_odf_asset_sources(OdfAsset::Vex, &[bytes], lsk);
    if part.parsed == 0 {
        eprintln!("{label}: parse void — {} B", bytes.len());
        return;
    }
    eprintln!(
        "{label}: {} orbit records, {} kept ({} discarded)",
        part.parsed, part.kept, part.skipped
    );
    merged.extend(rows);
    uplink_bands.extend(bands);
    census.sources += part.sources;
    census.parsed += part.parsed;
    census.kept += part.kept;
    census.skipped += part.skipped;
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let inputs: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| a.as_str() == "--input")
        .filter_map(|(i, _)| args.get(i + 1).cloned())
        .collect();
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let mut merged: Vec<[f64; 9]> = Vec::new();
    let mut uplink_bands: Vec<Option<i64>> = Vec::new();
    let mut census = odf::OdfMergeCensus::default();
    if inputs.is_empty() {
        for volume in VOLUMES {
            let rels = files_of(volume);
            eprintln!("{volume}/ODF: {} files", rels.len());
            for rel in rels {
                let url = format!("{BASE}{volume}{ODF_DIR}{rel}");
                let Some(bytes) = fetch_raw_bytes(&url) else {
                    eprintln!("{volume}/{rel}: fetch void ({url})");
                    continue;
                };
                merge_bytes(
                    &format!("{volume}/{rel}"),
                    &bytes,
                    &lsk,
                    &mut merged,
                    &mut uplink_bands,
                    &mut census,
                );
            }
        }
    } else {
        for path in &inputs {
            match std::fs::read(path) {
                Ok(bytes) => merge_bytes(
                    path,
                    &bytes,
                    &lsk,
                    &mut merged,
                    &mut uplink_bands,
                    &mut census,
                ),
                Err(e) => eprintln!("read {path} returned void: {e}"),
            }
        }
    }
    if merged.is_empty() {
        eprintln!(
            "no Venus Express VeRa ODF orbit samples — the series stays unwritten (0 honored)"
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
        "vex_odf: {} raw ODF sources, {} records, {} samples kept ({} skipped), tdb {}..{}, stations {stations:?}, data_type {dts:?} — raw ODF read at runtime",
        census.sources,
        census.parsed,
        census.kept,
        census.skipped,
        merged[0][0],
        merged[merged.len() - 1][0]
    );
}
