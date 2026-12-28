use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::masie;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;
use std::path::Path;

const NETLOC: &str = "noaadata.apps.nsidc.org";
const DEFAULT_URL: &str =
    "https://noaadata.apps.nsidc.org/NOAA/G02186/masie_4km_allyears_extent_sqkm.csv";
const OUT_PATH: &str = "data/masie_ice_extent.csv";
const COMPILER: &str = "tools/harvest/src/bin/masie_compiler.rs";
const FORMAT: &str = "masie_ice_extent";
const TTL: f64 = 86400.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn arg_values(args: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            if let Some(v) = args.get(i + 1) {
                out.push(v.clone());
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

fn slug(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn combine_raw(texts: &[String]) -> Option<String> {
    let first = texts.first()?;
    if texts.len() == 1 {
        return Some(first.clone());
    }
    let header_idx = first
        .lines()
        .position(|l| l.trim_start().starts_with("yyyyddd"))?;
    let mut out = String::new();
    for line in first.lines().take(header_idx + 1) {
        out.push_str(line);
        out.push('\n');
    }
    for text in texts {
        for line in text.lines().skip(header_idx + 1) {
            if line.trim().is_empty() {
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    Some(out)
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(args, "--out") {
        Some(v) => v,
        None => OUT_PATH.to_string(),
    };
    let inputs = arg_values(args, "--input");

    let mut texts: Vec<String> = Vec::new();
    let mut origin = String::new();

    if inputs.is_empty() {
        let url = match arg_value(args, "--url") {
            Some(v) => v,
            None => DEFAULT_URL.to_string(),
        };
        let bytes = fetch_raw_bytes(&url).ok_or_else(|| format!("{url}: fetch returned void"))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        origin = url;
        texts.push(text);
    } else {
        for path in &inputs {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("read {path} returned void: {e}"))?;
            origin = path.clone();
            texts.push(text);
        }
    }

    let mut names: Option<Vec<String>> = None;
    for text in &texts {
        let (n, _) = masie::parse_csv(text).ok_or_else(|| {
            "no MASIE header line (yyyyddd…) found — the raw CSV stays unwritten".to_string()
        })?;
        match &names {
            Some(existing) if *existing != n => {
                return Err("masie: region header differs from the first file — the raw CSV stays unwritten".to_string());
            }
            Some(_) => {}
            None => names = Some(n),
        }
    }
    let names = names.ok_or_else(|| "no MASIE header line found".to_string())?;
    let combined = combine_raw(&texts)
        .ok_or_else(|| "no MASIE input — the raw CSV stays unwritten".to_string())?;
    let (_, rows) = masie::parse_csv(&combined)
        .ok_or_else(|| "MASIE CSV carries no measured row".to_string())?;
    let series = masie::parse_series(&combined).ok_or_else(|| {
        "no measured extent — the raw CSV stays unwritten (0 honored)".to_string()
    })?;
    let missing = names.len() * rows.len() - series.len().min(names.len() * rows.len());

    if let Some(parent) = Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create parent returned void: {e}"))?;
        }
    }
    std::fs::write(&out, &combined).map_err(|e| format!("write {out} returned void: {e}"))?;

    let sha = sha256_hex(combined.as_bytes());
    eprintln!(
        "{out}: {} records ({} absent cells skipped), {} regions, {} bytes, sha256 {}",
        series.len(),
        missing,
        names.len(),
        combined.len(),
        sha
    );

    let out_name = match Path::new(&out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.clone(),
    };
    println!("url local/{NETLOC}/{out_name}");
    println!("origin {origin}");
    println!("compiler {COMPILER}");
    println!("sha256 {sha}");
    println!("format {FORMAT}");
    println!("ttl {}", TTL as u64);
    for name in &names {
        let s = slug(name);
        println!(
            "quantity masie_ice_extent_{s} masie_ice_extent_{s} inverse-square area m2 86400 0.0 0.0"
        );
    }

    if ci_mode && !keep_local(NETLOC, &out) {
        return Err(format!("{out}: CDN upload returned void"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("masie_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_and_combine_keep_the_native_header() {
        assert_eq!(slug("Northern_Hemisphere"), "northern_hemisphere");
        let text = "MASIE\n yyyyddd, (0) Northern_Hemisphere, (1) Beaufort_Sea\n 2006001,1.0,2.0\n";
        let combined = combine_raw(&[text.to_string(), text.to_string()]).unwrap();
        assert_eq!(combined.matches("yyyyddd").count(), 1);
        assert_eq!(combined.matches("2006001").count(), 2);
    }
}
