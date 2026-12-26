use omegaflow::archivar::fetch_raw;
use omegaflow::archivar::geo::{parse_geo_records_tsv, write_geo_records_tsv};
use omegaflow::archivar::noaa_nodd::{filter_window, parse_ghcn, parse_ghcn_stations, tdb_window};
use omegaflow::cdn::keep_local;
use omegaflow::lsk::parse as parse_lsk;

const NETLOC: &str = "noaa-ghcn-pds.s3.amazonaws.com";
const BUCKET: &str = "https://noaa-ghcn-pds.s3.amazonaws.com";

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let station = match arg_value(&args, "--station") {
        Some(v) => v,
        None => {
            eprintln!("--station (GHCN-D id, e.g. USW00094728) required");
            std::process::exit(1);
        }
    };
    let year: i64 = match arg_value(&args, "--year").and_then(|v| v.parse().ok()) {
        Some(v) => v,
        None => {
            eprintln!("--year (e.g. 2025) required");
            std::process::exit(1);
        }
    };
    let month: Option<i64> = arg_value(&args, "--month").and_then(|v| v.parse().ok());
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            eprintln!("--out <path> required");
            std::process::exit(1);
        }
    };
    let lsk = match arg_value(&args, "--lsk")
        .and_then(|p| omegaflow::archivar::fetch::read_text_url_or_file(&p))
        .and_then(|t| parse_lsk(&t))
    {
        Some(l) => l,
        None => {
            eprintln!("--lsk absent — the TDB conversion stays void");
            std::process::exit(1);
        }
    };

    let stations_text = match fetch_raw(&format!("{BUCKET}/ghcnd-stations.txt"), None, &[]) {
        Some(t) => t,
        None => {
            eprintln!("ghcnd-stations.txt fetch void");
            std::process::exit(1);
        }
    };
    let anchors = parse_ghcn_stations(&stations_text);
    let anchor = match anchors.get(&station).copied() {
        Some(a) => a,
        None => {
            eprintln!("{station}: no anchor in ghcnd-stations.txt — the TSV stays unwritten");
            std::process::exit(1);
        }
    };
    let text = match fetch_raw(&format!("{BUCKET}/csv/by_station/{station}.csv"), None, &[]) {
        Some(t) => t,
        None => {
            eprintln!("{station}: station csv fetch void");
            std::process::exit(1);
        }
    };
    let records = parse_ghcn(&text, anchor, &lsk);
    let (start, end) = match tdb_window(year, month, &lsk) {
        Some(w) => w,
        None => {
            eprintln!("{station}: window reads void — the TSV stays unwritten");
            std::process::exit(1);
        }
    };
    let records = filter_window(records, start, end);
    if records.is_empty() {
        eprintln!(
            "{station}: no measured records in the window — the TSV stays unwritten (0 honored)"
        );
        std::process::exit(1);
    }
    let Some(text) = write_geo_records_tsv(&records) else {
        eprintln!("{out}: a record is not finite — the TSV stays unwritten");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &text).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    match parse_geo_records_tsv(&text) {
        Some(parsed) if parsed.len() == records.len() => eprintln!(
            "{station}: {} geo records written, roundtrip parses",
            parsed.len()
        ),
        _ => {
            eprintln!("{out}: roundtrip parse void — the TSV stays unverified");
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}
