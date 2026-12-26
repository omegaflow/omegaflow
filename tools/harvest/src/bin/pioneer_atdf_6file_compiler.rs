use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::atdf::{
    S_BAND_REF_HI, S_BAND_REF_LO, format_skyfreq_csv, parse_skyfreq_csv, reduce_skyfreq,
};

const BASE: &str = "https://spdf.gsfc.nasa.gov/pub/data/pioneer/pioneer10/radio/Data";
const FILES: &[&str] = &[
    "ATDF_Data-Files_CMarkwardt_Readable/SC23-87361172500-88078042912.TDF",
    "ATDF_Data-Files_CMarkwardt_Readable/SC23-88063171500-88169011500.TDF",
    "ATDF_Data-Files_CMarkwardt_Readable/SC23-88168163000-88263042950.TDF",
    "ATDF_Data-Files_CMarkwardt_Readable/SC23-88334163000-88337043000.TDF",
    "ATDF_Data-Files_CMarkwardt_Readable/pioneer10.fl1",
    "ATDF_Data-Files_CMarkwardt_Readable/pioneer10.fl2",
];

fn jd_date(tdb_s: f64) -> String {
    let jd = 2451545.0 + tdb_s / 86400.0;
    let unix_day = (jd - 2440587.5).round() as i64;
    match omegaflow::spectral::civil_from_days(unix_day) {
        Some((y, m, d)) => format!("{y:04}-{m:02}-{d:02}"),
        None => format!("tdb {tdb_s:.0} s"),
    }
}

fn main() {
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the series stays unwritten (0 honored)");
        return;
    };
    let mut merged: Vec<[f64; 14]> = Vec::new();
    for (fid, rel) in FILES.iter().enumerate() {
        let url = format!("{BASE}/{rel}");
        let Some(bytes) = fetch_raw_bytes(&url) else {
            eprintln!("{rel}: fetch void ({url})");
            continue;
        };
        if let Some(samples) =
            reduce_skyfreq(rel, fid as f64, &bytes, &lsk, S_BAND_REF_LO, S_BAND_REF_HI)
        {
            merged.extend(samples);
        }
    }
    if merged.is_empty() {
        eprintln!("no fsky samples — the series stays unwritten (0 honored)");
        return;
    }
    merged.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let out = "sources/spdf.gsfc.nasa.gov/pioneer10_skyfreq_6file.csv";
    let csv = format_skyfreq_csv(&merged);
    if let Some(parent) = std::path::Path::new(out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(out, csv.as_bytes()).is_err() {
        eprintln!("write {out} void");
        return;
    }
    match parse_skyfreq_csv(csv.as_bytes()) {
        Some(parsed) if parsed.len() == merged.len() => {
            let d0 = parsed[0];
            let d1 = parsed[parsed.len() - 1];
            let mut f: Vec<f64> = parsed.iter().map(|r| r[1]).collect();
            f.sort_by(f64::total_cmp);
            let fmed = f[f.len() / 2];
            eprintln!(
                "{out}: {} Samples ({}..{}), fsky {:.3e}..{:.3e} Hz (Median {:.6e} Hz), {} B — raw CSV parses",
                parsed.len(),
                jd_date(d0[0]),
                jd_date(d1[0]),
                d1[1],
                d0[1],
                fmed,
                csv.len()
            );
        }
        _ => {
            eprintln!("{out}: raw CSV parse void — the series stays unverified");
        }
    }
}
