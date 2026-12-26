use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::viking_text;
use omegaflow::cdn::keep_local;

const RANGE_URL: &str = "https://ssd.jpl.nasa.gov/dat/planets/vikingrange.txt";
const DIFFERENCED_URL: &str = "https://ssd.jpl.nasa.gov/dat/planets/vikingdoppler.txt";
const FAMILY_TAG: &str = "ssd.jpl.nasa.gov-planets";
const OUT: &str = "sources/ssd.jpl.nasa.gov/viking_lander_tracking.txt";

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let ci_mode = std::env::args().any(|a| a == "--ci-mode");
    let mut raw = Vec::new();
    let mut total = 0usize;
    for (label, url) in [("range", RANGE_URL), ("differenced", DIFFERENCED_URL)] {
        let Some(bytes) = fetch_raw_bytes(url) else {
            eprintln!("{label}: fetch void ({url})");
            continue;
        };
        let Some(rows) = viking_text::parse_text(&bytes) else {
            eprintln!("{label}: parse void — {} B", bytes.len());
            continue;
        };
        total += rows.len();
        raw.extend_from_slice(&bytes);
        if !raw.ends_with(b"\n") {
            raw.push(b'\n');
        }
        eprintln!("{label}: {} samples in raw text", rows.len());
    }
    if total == 0 {
        eprintln!("no Viking tracking samples — the raw text stays unwritten (0 honored)");
        return;
    }
    if let Some(parent) = std::path::Path::new(OUT).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(OUT, &raw).is_err() {
        eprintln!("write {OUT} void");
        return;
    }
    let parsed = match viking_text::parse_series(&raw) {
        Some(rows) => rows,
        None => {
            eprintln!("{OUT}: raw parse void — the series stays unverified");
            if ci_mode {
                std::process::exit(2);
            }
            return;
        }
    };
    eprintln!(
        "{OUT}: {} samples, {} B — raw text parses",
        parsed.len(),
        raw.len()
    );
    if ci_mode && !keep_local(FAMILY_TAG, OUT) {
        std::process::exit(2);
    }
}
