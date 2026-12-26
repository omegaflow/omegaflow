use omegaflow::archivar::exofop;
use omegaflow::cdn::keep_local;
use std::process::Command;

const PIPE_URL: &str = "https://exofop.ipac.caltech.edu/tess/download_toi.php?sort=toi&output=pipe";
const CDN_TAG: &str = "exofop.ipac.caltech.edu";
const DEFAULT_OUT: &str = "data/exofop.ipac.caltech.edu/exofop_toi.csv";

fn fetch_pipe(url: &str) -> Option<String> {
    let out = Command::new("curl")
        .arg("-sS")
        .arg("-L")
        .arg("--max-time")
        .arg("120")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        String::from_utf8(out.stdout).ok()
    } else {
        eprintln!(
            "exofop fetch {}: {}",
            url,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().collect();
    let mut out: Option<String> = None;
    let mut ci_mode = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                out = args.get(i + 1).cloned();
                i += 1;
            }
            "--ci-mode" => ci_mode = true,
            _ => {}
        }
        i += 1;
    }
    if args.iter().any(|a| a == "--out-bin") {
        eprintln!("exofop_compiler: --out-bin refused — raw ExoFOP pipe CSV is the asset");
        std::process::exit(1);
    }
    let out_path = match out {
        Some(path) => path,
        None => DEFAULT_OUT.to_string(),
    };
    let body = match fetch_pipe(PIPE_URL) {
        Some(b) => b,
        None => {
            eprintln!("exofop pipe fetch: no content");
            std::process::exit(2);
        }
    };
    let rows = match exofop::parse_toi_csv(body.as_bytes()) {
        Some(rows) => rows,
        None => {
            eprintln!(
                "exofop pipe: {} B carry no measured TOI row — the raw CSV stays unwritten (0 honored)",
                body.len()
            );
            std::process::exit(1);
        }
    };
    if let Some(parent) = std::path::Path::new(&out_path).parent()
        && !parent.as_os_str().is_empty()
        && std::fs::create_dir_all(parent).is_err()
    {
        eprintln!("exofop: create parent dir of {out_path} void");
        std::process::exit(1);
    }
    if std::fs::write(&out_path, body.as_bytes()).is_err() {
        eprintln!("exofop: write {out_path} void");
        std::process::exit(1);
    }
    match std::fs::read(&out_path) {
        Ok(bytes) => match exofop::parse_toi_csv(&bytes) {
            Some(parsed) if parsed.len() == rows.len() => {
                eprintln!(
                    "exofop: {} records, {} B -> {out_path} (raw pipe CSV verified)",
                    parsed.len(),
                    body.len()
                );
            }
            _ => {
                eprintln!("exofop: {out_path}: raw CSV roundtrip void");
                std::process::exit(1);
            }
        },
        Err(_) => {
            eprintln!("exofop: read {out_path} returned void");
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local(CDN_TAG, &out_path) {
        eprintln!("upload: {} did not reach the CDN", out_path);
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omegaflow::archivar::exofop::parse_row;

    const ROW: &str = "231663901|101.01||5|5|5|5|5|5|5|86.8|209.9|115.19|63.3|0|1|3|KP|KP|12.4069|0.006||1|spoc-s01-s69-b0A-KP|SPOC|21:14:56.88|-55:52:18.71|12.641|0.044|-16.011|0.041|2458326.009117|0.00013154597|1.43036994965074|0.00000077233494|1.61659940399439|0.019208942|20.784|0.200653|18960.7122943629|184.79134|13.1874503075824|.6576402|1281.2408253875|1525.90480889146|151.72173|375.31|4.411|5600||4.48851||.890774011611938|.0438467|||1.05|.129454|1,27,67|2018-09-05|2024-09-06|2025-07-31 12:59:22|WASP-46 b";

    #[test]
    fn raw_row_keeps_measured_values() {
        let rec = parse_row(ROW).unwrap();
        assert_eq!(rec.tic_id, 231663901);
        assert!((rec.ra_deg - 318.737).abs() < 1e-3);
        assert!((rec.dec_deg + 55.871864).abs() < 1e-5);
        assert!((rec.depth_ppm - 18960.7122943629).abs() < 1e-6);
    }

    #[test]
    fn raw_row_void_on_empty_ra() {
        let cells = ROW.split('|').collect::<Vec<_>>();
        let mut missing = cells;
        missing[25] = "";
        assert!(parse_row(&missing.join("|")).is_none());
    }
}
