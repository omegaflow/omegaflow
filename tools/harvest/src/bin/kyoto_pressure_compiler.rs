use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::kyoto_pressure::parse_zip_with;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;

const NETLOC: &str = "zenodo.org";
const LIVE_ZIP: &str = "https://zenodo.org/records/8098323/files/data.zip";
const CDN_ZIP: &str = "local/zenodo.org/data.zip";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = match arg_value(&args, "--out").or_else(|| arg_value(&args, "--out-bin")) {
        Some(v) => v,
        None => "data/zenodo.org/kyoto_pressure.zip".to_string(),
    };
    if std::path::Path::new(&out)
        .extension()
        .is_some_and(|e| e == "bin")
    {
        eprintln!("{out}: a .bin derivative is refused; write the raw Zenodo zip");
        std::process::exit(1);
    }
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let archive = match arg_value(&args, "--url") {
        Some(u) => fetch_raw_bytes(&u),
        None => fetch_raw_bytes(CDN_ZIP).or_else(|| fetch_raw_bytes(LIVE_ZIP)),
    };
    let Some(archive) = archive else {
        eprintln!(
            "kyoto pressure: the Zenodo data.zip stayed unreadable (CDN mirror + live both void) — pending"
        );
        std::process::exit(1);
    };
    let Some(lsk) = omegaflow::archivar::embedded_lsk() else {
        eprintln!(
            "kyoto pressure: naif0012 table void — the TDB epoch stays void (no fabricated epoch)"
        );
        std::process::exit(1);
    };
    let Some(records) = parse_zip_with(&archive, &lsk) else {
        eprintln!(
            "kyoto pressure: raw zip carries no readable data/*.txt pressure rows (0 honored)"
        );
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    if std::fs::write(&out, &archive).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    eprintln!(
        "{out}: {} surface-pressure records read from raw zip ({} B, sha256 {}), raw stays the asset",
        records.len(),
        archive.len(),
        sha256_hex(&archive)
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}
