use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::{embedded_lsk, quaoar_occlt};
use omegaflow::cdn::keep_local;

const NETLOC: &str = "zenodo.org";
const ZIP_URL: &str = "https://zenodo.org/api/records/21185812/files/Quaoar_paper.zip/content";
const DEFAULT_OUT: &str = "sources/zenodo.org/quaoar_occlt.zip";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => DEFAULT_OUT.to_string(),
    };
    let lsk = match embedded_lsk() {
        Some(l) => l,
        None => {
            eprintln!("embedded naif0012 parses void — the epoch conversion stays unread");
            std::process::exit(1);
        }
    };
    let zip = match fetch_raw_bytes(ZIP_URL) {
        Some(b) => b,
        None => {
            eprintln!("{ZIP_URL}: fetch void");
            std::process::exit(1);
        }
    };
    let Some(records) = quaoar_occlt::parse_zip_records(&zip, &lsk) else {
        eprintln!("{ZIP_URL}: no measured sample in the zip — absent (0 honored)");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).ok();
    }
    if std::fs::write(&out, &zip).is_err() {
        eprintln!("write {out} void");
        std::process::exit(1);
    }
    eprintln!(
        "{out}: {} records in raw zip ({} B, {ZIP_URL}), raw zip parses",
        records.len(),
        zip.len()
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}
