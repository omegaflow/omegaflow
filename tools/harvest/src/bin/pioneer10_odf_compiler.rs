use std::collections::BTreeMap;

use omegaflow::odf::{OdfAsset, load_odf_asset};

fn year_of(tdb_s: f64) -> Option<u32> {
    let jd = 2451545.0 + tdb_s / 86400.0;
    let unix_day = (jd - 2440587.5).round() as i64;
    omegaflow::spectral::civil_from_days(unix_day).map(|(y, _m, _d)| y)
}

fn jd_date(tdb_s: f64) -> String {
    let jd = 2451545.0 + tdb_s / 86400.0;
    let unix_day = (jd - 2440587.5).round() as i64;
    match omegaflow::spectral::civil_from_days(unix_day) {
        Some((y, m, d)) => format!("{y:04}-{m:02}-{d:02}"),
        None => format!("tdb {tdb_s:.0} s"),
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let loaded = match load_odf_asset(OdfAsset::Pioneer10) {
        Ok(loaded) => loaded,
        Err(reason) => {
            eprintln!("pioneer10 raw ODF void ({reason}) — the series stays unwritten (0 honored)");
            if ci_mode {
                std::process::exit(1);
            }
            return;
        }
    };
    for name in &loaded.missing {
        eprintln!("pioneer10 raw ODF source absent: {name}");
    }
    let merged = loaded.rows;
    eprintln!(
        "pioneer10 raw ODF: {} sources, {} parsed, {} kept ({} skipped)",
        loaded.census.sources, loaded.census.parsed, loaded.census.kept, loaded.census.skipped
    );
    if merged.is_empty() {
        eprintln!("no P10-ODF samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    let d0 = merged[0];
    let d1 = merged[merged.len() - 1];
    eprintln!(
        "{} samples, {}..{} (tdb), raw ODF sources read at runtime",
        merged.len(),
        jd_date(d0[0]),
        jd_date(d1[0])
    );

    let mut per_year: BTreeMap<i64, usize> = BTreeMap::new();
    for r in &merged {
        if let Some(y) = year_of(r[0])
            && (1985..=2000u32).contains(&y)
        {
            *per_year.entry(y as i64).or_insert(0) += 1;
        }
    }
    eprintln!("p10-odf per-year census (1985–2000): {per_year:?}");

    let mut per_mode: BTreeMap<i64, usize> = BTreeMap::new();
    for r in &merged {
        *per_mode.entry(r[5] as i64).or_insert(0) += 1;
    }
    eprintln!("p10-odf data_type census: {per_mode:?}");
}
