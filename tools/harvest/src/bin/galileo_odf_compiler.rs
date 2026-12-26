use omegaflow::odf::{OdfAsset, load_odf_asset};

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let loaded = match load_odf_asset(OdfAsset::Galileo) {
        Ok(loaded) => loaded,
        Err(reason) => {
            eprintln!("galileo raw ODF void ({reason}) — the series stays unwritten (0 honored)");
            if ci_mode {
                std::process::exit(1);
            }
            return;
        }
    };
    for name in &loaded.missing {
        eprintln!("galileo raw ODF source absent: {name}");
    }
    eprintln!(
        "galileo raw ODF: {} sources, {} parsed, {} kept ({} skipped)",
        loaded.census.sources, loaded.census.parsed, loaded.census.kept, loaded.census.skipped
    );
    let parsed = loaded.rows;
    if parsed.is_empty() {
        eprintln!("no galileo ODF orbit samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    let d0 = parsed[0];
    let d1 = parsed[parsed.len() - 1];
    let mut stations: Vec<i64> = parsed.iter().map(|r| r[3] as i64).collect();
    stations.sort_unstable();
    stations.dedup();
    let mut dts: Vec<i64> = parsed.iter().map(|r| r[5] as i64).collect();
    dts.sort_unstable();
    dts.dedup();
    eprintln!(
        "{} orbit samples (tdb {}..{}), stations {stations:?}, data_type {dts:?}, raw ODF sources read at runtime",
        parsed.len(),
        d0[0],
        d1[0]
    );
}
