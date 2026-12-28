use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::mcon_event::parse_events;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;

const NETLOC: &str = "zenodo.org";
const URL: &str = "https://zenodo.org/api/records/22711679/files/CorrOnsFiles.zip/content";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(args, "--out").or_else(|| arg_value(args, "--out-bin")) {
        Some(v) if v.ends_with(".bin") => {
            return Err(format!(
                "{v}: a .bin derivative is refused; keep the raw zip"
            ));
        }
        Some(v) => v,
        None => "mcpherron_onsets.zip".to_string(),
    };
    let bytes = match arg_value(args, "--in") {
        Some(path) => {
            std::fs::read(&path).map_err(|e| format!("read {path} returned void: {e}"))?
        }
        None => fetch_raw_bytes(URL).ok_or_else(|| format!("{URL}: fetch void"))?,
    };
    let events = parse_events(&bytes).ok_or_else(|| {
        format!("{URL}: no onset list parsed — the raw zip stays unwritten (0 honored)")
    })?;
    std::fs::write(&out, &bytes).map_err(|e| format!("write {out} returned void: {e}"))?;
    eprintln!(
        "{out}: {} onsets, raw {} byte(s), sha256 {}",
        events.len(),
        bytes.len(),
        sha256_hex(&bytes)
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        return Err(format!("{out}: CDN upload returned void"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!(
            "usage: mcpherron_compiler [--in <CorrOnsFiles.zip>] [--out <name.zip>] [--ci-mode]"
        );
        std::process::exit(2);
    }
    if let Err(msg) = run(&args) {
        eprintln!("mcpherron_compiler: {msg}");
        std::process::exit(1);
    }
}
