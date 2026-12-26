use omegaflow::archivar::glm_l1b::parse_raw_with;
use omegaflow::cdn::keep_local;
use omegaflow::lsk::{LeapSeconds, parse as parse_lsk};
use std::process::Command;

const NETLOC: &str = "ghrc.nasa.gov";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_secret(text: &str, key: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key && !v.trim().is_empty() {
                found = Some(v.trim().to_string());
            }
        }
    }
    found
}

fn secret(name: &str) -> Option<String> {
    if let Ok(v) = std::env::var(name) {
        if !v.is_empty() {
            return Some(v);
        }
    }
    let body = std::fs::read_to_string(".secrets.local").ok()?;
    parse_secret(&body, name)
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sSLf")
        .arg("--retry")
        .arg("3")
        .arg("--max-time")
        .arg("240");
    if let Some(token) = secret("EARTHDATA_EDL_TOKEN") {
        cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
    }
    let out = cmd.arg(url).output().ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        eprintln!(
            "fetch {}: {}",
            url,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn granule_bytes(path_or_url: &str) -> Option<Vec<u8>> {
    if let Ok(b) = std::fs::read(path_or_url) {
        return Some(b);
    }
    fetch(path_or_url)
}

fn run(out_path: &str, granules: &[String], lsk: &LeapSeconds, ci: bool) -> Result<(), String> {
    if granules.len() != 1 {
        return Err(
            "the raw NetCDF granule is the asset — pass exactly one --granule; no merged derivative is written"
                .to_string(),
        );
    }
    if std::path::Path::new(out_path)
        .extension()
        .is_some_and(|e| e == "bin")
    {
        return Err(format!(
            "{out_path}: a .bin derivative is refused; write the raw .nc granule"
        ));
    }
    let src = &granules[0];
    let bytes = granule_bytes(src).ok_or(format!("{src} stayed unreadable"))?;
    let records = parse_raw_with(&bytes, lsk)
        .ok_or(format!("{src}: raw NetCDF carries no measured event"))?;
    if let Some(parent) = std::path::Path::new(out_path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create {out_path}: {e}"))?;
        }
    }
    std::fs::write(out_path, &bytes).map_err(|e| format!("{out_path}: {e}"))?;
    eprintln!(
        "{out_path}: {} raw NetCDF bytes kept, {} events, sha256 {}",
        bytes.len(),
        records.len(),
        omegaflow::sha256::sha256_hex(&bytes)
    );
    if ci && !keep_local(NETLOC, out_path) {
        return Err(format!("{out_path}: CDN upload returned void"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = match arg_value(&args, "--out") {
        Some(p) => p,
        None => {
            eprintln!("glm_l1b_compiler: --out <file.nc> absent — the output path is never silent");
            std::process::exit(1);
        }
    };
    let ci = args.iter().any(|a| a == "--ci-mode");
    let granules: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| a.as_str() == "--granule")
        .filter_map(|(i, _)| args.get(i + 1))
        .cloned()
        .collect();
    if granules.is_empty() {
        eprintln!("glm_l1b_compiler: --granule <url|path> absent — refused");
        std::process::exit(1);
    }
    let lsk_path = match arg_value(&args, "--lsk") {
        Some(p) => p,
        None => {
            eprintln!("glm_l1b_compiler: --lsk <naif0012.tls> absent — the TDB clock stays unread");
            std::process::exit(1);
        }
    };
    let lsk_text = match omegaflow::archivar::fetch::read_text_source(&lsk_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "glm_l1b_compiler: {} unreadable: {e} — the TDB clock stays unread",
                lsk_path
            );
            std::process::exit(1);
        }
    };
    let Some(lsk) = parse_lsk(&lsk_text) else {
        eprintln!(
            "glm_l1b_compiler: {} parses void — the leap table stays unread",
            lsk_path
        );
        std::process::exit(1);
    };
    if let Err(msg) = run(&out, &granules, &lsk, ci) {
        eprintln!("glm_l1b_compiler: {msg}");
        std::process::exit(1);
    }
}
