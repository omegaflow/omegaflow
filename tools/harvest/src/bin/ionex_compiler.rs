use omegaflow::cdn::keep_local;
use omegaflow::inflate::gunzip;
use omegaflow::ionex::parse_gim;
use omegaflow::lzw::uncompress_z;
use omegaflow::sha256::sha256_hex;
use std::process::Command;

const NETLOC: &str = "cddis.nasa.gov";

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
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
            "fetch {url} returned ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b
}

fn is_lzw(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0] == 0x1f && bytes[1] == 0x9d
}

fn raw_of_source(url: &str) -> Option<Vec<u8>> {
    if secret("EARTHDATA_EDL_TOKEN").is_none() {
        eprintln!(
            "EARTHDATA_EDL_TOKEN absent — the environment and .secrets.local carry no token (0 honored)"
        );
        return None;
    }
    fetch(url)
}

fn run(out_path: &str, raw: Vec<u8>, label: &str, ci: bool) -> Result<(), String> {
    let bytes = if is_gzip(&raw) {
        match gunzip(&raw) {
            Some(b) => b,
            None => return Err(format!("{label}: gunzip returned void")),
        }
    } else if is_lzw(&raw) {
        match uncompress_z(&raw) {
            Some(b) => b,
            None => return Err(format!("{label}: uncompress_z returned void")),
        }
    } else {
        raw.clone()
    };
    let text = String::from_utf8_lossy(&bytes);
    let grids = parse_gim(&text, -1.0);
    if grids.is_empty() {
        return Err(format!(
            "{label}: carries no TEC map — the raw source stays unwritten (0 honored)"
        ));
    }
    let cells: usize = grids.iter().map(|g| g.cells.len()).sum();
    let mut epochs: Vec<f64> = grids.iter().map(|g| g.epoch_unix).collect();
    epochs.sort_by(f64::total_cmp);
    eprintln!(
        "{label}: {} TEC maps, {} cells — epochs {}..{}",
        grids.len(),
        cells,
        epochs[0],
        epochs[epochs.len() - 1]
    );
    if let Some(parent) = std::path::Path::new(out_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_path, &raw).map_err(|e| format!("{out_path}: {e}"))?;
    eprintln!(
        "{out_path}: raw IONEX kept ({} B, sha256 {}), {} TEC maps (TECU)",
        raw.len(),
        sha256_hex(&raw),
        grids.len()
    );
    if ci && !keep_local(NETLOC, out_path) {
        return Err(format!("{out_path}: CDN upload returned void"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out_path) = arg_value(&args, "--out") else {
        eprintln!(
            "ionex_compiler: --out <asset.INX.gz|asset.inx> absent — the output path is never silent"
        );
        std::process::exit(1);
    };
    let ci = args.iter().any(|a| a == "--ci-mode");
    let (raw, label) = match arg_value(&args, "--input") {
        Some(path) => match std::fs::read(&path) {
            Ok(b) => (b, path),
            Err(e) => {
                eprintln!("read {path} returned void: {e}");
                std::process::exit(1);
            }
        },
        None => match arg_value(&args, "--url") {
            Some(url) => match raw_of_source(&url) {
                Some(b) => (b, url),
                None => {
                    eprintln!("{url}: fetch void");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!(
                    "ionex_compiler: --input <file.INX.gz|file.INX.Z> or --url <https://…/IGS0OPSRAP_….INX.gz> required — refused"
                );
                std::process::exit(1);
            }
        },
    };
    if let Err(msg) = run(&out_path, raw, &label, ci) {
        eprintln!("ionex_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_gzip_reads_the_magic() {
        assert!(is_gzip(&[0x1f, 0x8b, 0x08, 0x00]));
        assert!(!is_gzip(b"not gzip"));
        assert!(!is_gzip(&[]));
        assert!(!is_gzip(&[0x1f]));
    }

    #[test]
    fn is_lzw_reads_the_magic() {
        assert!(is_lzw(&[0x1f, 0x9d, 0x10]));
        assert!(!is_lzw(&[0x1f, 0x8b, 0x08]));
        assert!(!is_lzw(b"not lzw"));
        assert!(!is_lzw(&[]));
        assert!(!is_lzw(&[0x1f, 0x9d]));
    }

    #[test]
    fn run_keeps_the_raw_ionex_bytes_and_parses_the_measured_tec() {
        let mut body = String::new();
        body.push_str(
            "     1                                                      START OF TEC MAP\n",
        );
        body.push_str(
            "  2024     1     1     1     0     0                        EPOCH OF CURRENT MAP\n",
        );
        for lat in [87.5f64, 85.0] {
            body.push_str(&format!(
                "  {lat:>6.1}{:>6.1}{:>6.1}{:>6.1}{:>6.1}                            LAT/LON1/LON2/DLON/H\n",
                0.0, 5.0, 5.0, 450.0
            ));
            body.push_str("   10   10\n");
        }
        body.push_str(
            "     1                                                      END OF TEC MAP\n",
        );
        let raw = body.into_bytes();
        let out = std::env::temp_dir().join(format!(
            "ionex_compiler_raw_test_{}.INX",
            std::process::id()
        ));
        let out_s = out.to_string_lossy().into_owned();
        run(&out_s, raw.clone(), "synthetic", false).expect("raw ionex keeps and parses");
        assert_eq!(std::fs::read(&out).unwrap(), raw);
        let grids = parse_gim(
            std::str::from_utf8(&std::fs::read(&out).unwrap()).unwrap(),
            -1.0,
        );
        assert_eq!(grids.len(), 1);
        assert_eq!(grids[0].nlat, 2);
        assert_eq!(grids[0].nlon, 2);
        assert!(grids[0].cells.iter().all(|v| (*v - 1.0).abs() < 1e-12));
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn lzw_blob_selects_the_decode_branch() {
        let hex = "1f9d1074d0940131260c1d1069dc800028104d418501073a44f8906141";
        let blob: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex pair"))
            .collect();
        assert!(is_lzw(&blob));
        assert_eq!(
            uncompress_z(&blob).expect("fixture decodes"),
            b"the cat in the hat the cat in the hat"
        );
    }
}
