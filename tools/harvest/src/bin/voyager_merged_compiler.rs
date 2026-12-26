use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::voyager_merged;
use omegaflow::cdn::keep_local;

const NETLOC: &str = "spdf.gsfc.nasa.gov";
const BASE: &str = "https://spdf.gsfc.nasa.gov/pub/data/voyager";
const HOUSES: &[(&str, &str)] = &[
    (
        "voyager1_daily.asc",
        "sources/spdf.gsfc.nasa.gov/voyager1_merged.asc",
    ),
    (
        "voyager2_daily.asc",
        "sources/spdf.gsfc.nasa.gov/voyager2_merged.asc",
    ),
];

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let ci_mode = std::env::args().any(|a| a == "--ci-mode");
    let mut all_ok = true;
    for (rel, out) in HOUSES {
        let Some(sc) = rel.split('_').next() else {
            eprintln!("{rel}: no spacecraft stem");
            all_ok = false;
            continue;
        };
        let url = format!("{BASE}/{sc}/merged/{rel}");
        let Some(bytes) = fetch_raw_bytes(&url) else {
            eprintln!("{sc}: fetch void ({url})");
            all_ok = false;
            continue;
        };
        let Some(rows) = voyager_merged::parse_series(&bytes) else {
            eprintln!("{sc}: parse void — {} B", bytes.len());
            all_ok = false;
            continue;
        };
        if let Some(parent) = std::path::Path::new(out).parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                eprintln!("{sc}: create {} void: {e}", parent.display());
                all_ok = false;
                continue;
            }
        }
        if std::fs::write(out, &bytes).is_err() {
            eprintln!("{sc}: write {out} void");
            all_ok = false;
            continue;
        }
        eprintln!(
            "{sc}: {out}: {} raw bytes kept, {} series samples, tdb {:.0}..{:.0}",
            bytes.len(),
            rows.len(),
            rows[0].0,
            rows[rows.len() - 1].0
        );
    }
    if ci_mode {
        if !all_ok {
            std::process::exit(2);
        }
        for (_, out) in HOUSES {
            if !keep_local(NETLOC, out) {
                std::process::exit(2);
            }
        }
    }
}
