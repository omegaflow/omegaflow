use omegaflow::archivar::spatial::parse_star_tsv;
use omegaflow::archivar::{embedded_lsk, fetch::read_bytes_source};
use omegaflow::cdn::keep_local;
use omegaflow::ztf::{curves_from_csv, parse_csv};
use std::collections::HashMap;
use std::process::Command;

const IRSA_BASE: &str = "https://irsa.ipac.caltech.edu/cgi-bin/ZTF/nph_light_curves";
const CDN_RELEASE: &str = "irsa.ipac.caltech.edu";

fn curl_csv(ra: f64, dec: f64, radius: f64) -> Option<String> {
    let url = format!("{IRSA_BASE}?POS=CIRCLE+{ra}+{dec}+{radius}&FORMAT=csv");
    let out = Command::new("curl")
        .arg("-sS")
        .arg("-L")
        .arg("--max-time")
        .arg("300")
        .arg("--retry")
        .arg("3")
        .arg("--retry-delay")
        .arg("2")
        .arg("-b")
        .arg("tmp/ztf_cookies.txt")
        .arg("-c")
        .arg("tmp/ztf_cookies.txt")
        .arg(&url)
        .output()
        .ok()?;
    if out.status.success() {
        String::from_utf8(out.stdout).ok()
    } else {
        eprintln!(
            "curl {}: {}",
            url,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn catalog_positions(path: &str, limit: usize) -> Vec<(f64, f64)> {
    let bytes = match read_bytes_source(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {}: {}", path, e);
            return Vec::new();
        }
    };
    let Some(records) = parse_star_tsv(&bytes) else {
        eprintln!(
            "{}: no measured star TSV header/columns — stars stay unqueried",
            path
        );
        return Vec::new();
    };
    records
        .into_iter()
        .take(limit)
        .map(|rec| (rec.ra_deg, rec.dec_deg))
        .collect()
}

fn probe_csv(path: &str) {
    let body = match std::fs::read_to_string(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {}: {}", path, e);
            return;
        }
    };
    let rows = parse_csv(&body);
    let mut bands: HashMap<String, usize> = HashMap::new();
    let mut min_mag = f64::INFINITY;
    let mut max_mag = f64::NEG_INFINITY;
    for r in &rows {
        *bands.entry(r.filtercode.clone()).or_insert(0) += 1;
        if r.mag < min_mag {
            min_mag = r.mag;
        }
        if r.mag > max_mag {
            max_mag = r.mag;
        }
    }
    eprintln!("rows: {}", rows.len());
    eprintln!("bands: {:?}", bands);
    if !rows.is_empty() {
        eprintln!("mag range: {} .. {}", min_mag, max_mag);
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().collect();
    let mut out: Option<String> = None;
    let mut ci_mode = false;
    let mut limit = usize::MAX;
    let mut radius = 0.02f64;
    let mut catalog: Option<String> = None;
    let mut cone: Option<(f64, f64)> = None;
    let mut probe: Option<String> = None;
    let mut sleep_ms: u64 = 250;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                out = args.get(i + 1).cloned();
                i += 1;
            }
            "--ci-mode" => ci_mode = true,
            "--limit" => {
                limit = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(usize::MAX);
                i += 1;
            }
            "--radius" => {
                radius = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0.02);
                i += 1;
            }
            "--catalog" => {
                catalog = args.get(i + 1).cloned();
                i += 1;
            }
            "--cone" => {
                let ra = args.get(i + 1).and_then(|s| s.parse().ok());
                let dec = args.get(i + 2).and_then(|s| s.parse().ok());
                cone = match (ra, dec) {
                    (Some(ra), Some(dec)) => Some((ra, dec)),
                    _ => None,
                };
                i += 2;
            }
            "--probe" => {
                probe = args.get(i + 1).cloned();
                i += 1;
            }
            "--sleep-ms" => {
                sleep_ms = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(250);
                i += 1;
            }
            _ => {
                eprintln!(
                    "usage: ztf_lightcurves_compiler --out <ztf_lightcurves.csv> [--ci-mode] [--limit N] [--radius deg] [--catalog <dr3_stars.tsv> | --cone <ra> <dec>] [--probe <file.csv>] [--sleep-ms N]"
                );
                return;
            }
        }
        i += 1;
    }
    if let Some(p) = probe {
        probe_csv(&p);
        return;
    }
    let Some(out_path) = out else {
        eprintln!("--out absent");
        return;
    };
    let targets = if let Some((ra, dec)) = cone {
        vec![(ra, dec)]
    } else if let Some(cat) = catalog {
        catalog_positions(&cat, limit)
    } else {
        eprintln!("--catalog or --cone absent");
        return;
    };
    if targets.is_empty() {
        eprintln!("targets empty — the asset stays unwritten (0 honored)");
        return;
    }
    let Some(lsk) = embedded_lsk() else {
        eprintln!("naif0012 table void — the TDB epoch stays void (no fabricated epoch)");
        return;
    };
    let _ = std::fs::create_dir_all("tmp");
    let mut header: Option<String> = None;
    let mut raw_rows = String::new();
    let mut queried = 0usize;
    for (n, (ra, dec)) in targets.iter().enumerate() {
        let Some(body) = curl_csv(*ra, *dec, radius) else {
            continue;
        };
        if parse_csv(&body).is_empty() {
            eprintln!("[{n}] ra {ra} dec {dec}: no measured ZTF rows returned");
            continue;
        }
        queried += 1;
        let mut lines = body.lines();
        if let Some(h) = lines.next() {
            if header.is_none() {
                header = Some(h.to_string());
            }
        }
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            raw_rows.push_str(line);
            raw_rows.push('\n');
        }
        eprintln!(
            "\r\x1b[K[{}] ra {} dec {}: {} raw CSV rows gathered",
            n,
            ra,
            dec,
            raw_rows.lines().count()
        );
        if sleep_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
        }
    }
    let Some(header) = header else {
        eprintln!("no CSV header measured — the asset stays unwritten (0 honored)");
        return;
    };
    let combined = format!("{header}\n{raw_rows}");
    let curves = curves_from_csv(&combined, &lsk);
    if curves.is_empty() {
        eprintln!("raw CSV carries no measurable ZTF curve — the asset stays unwritten (0 honored)");
        return;
    }
    let total_samples: usize = curves.iter().map(|c| c.samples.len()).sum();
    eprintln!(
        "\nztf curves: {} ({} samples) from {} target(s), all on the celestial sphere — {} awaiting z (plx 0.0, TNS crossmatch)",
        curves.len(),
        total_samples,
        queried,
        curves.len()
    );
    if std::fs::write(&out_path, combined.as_bytes()).is_err() {
        eprintln!("write {}: void", out_path);
        return;
    }
    if ci_mode && !keep_local(CDN_RELEASE, &out_path) {
        eprintln!("upload: {} did not reach the CDN", out_path);
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_ztf_csv_rows_parse_to_measured_curves() {
        let text = "oid,expid,hjd,mjd,mag,magerr,catflags,filtercode,ra,dec,chi\n\
ZTF18aaaaaag,1,58000.5,58000.1,15.2,0.03,0,zg,210.5,30.25,1.0\n\
ZTF18aaaaaag,2,58001.5,58001.1,15.4,0.03,0,zr,210.5,30.25,1.0\n";
        let rows = parse_csv(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].mag, 15.2);
        let lsk = embedded_lsk().expect("the embedded leap-second table parses");
        let curves = curves_from_csv(text, &lsk);
        assert_eq!(curves.len(), 2);
        assert_eq!(curves[0].samples.len(), 1);
    }

    #[test]
    fn catalog_positions_read_measured_star_tsv() {
        let path = std::env::temp_dir().join(format!(
            "omegaflow_ztf_catalog_{}.tsv",
            std::process::id()
        ));
        let tsv = "ra_deg\tdec_deg\tpm_ra_masyr\tpm_de_masyr\tplx_mas\tmag\tflux\tcolor_index\trv_m_s\tsigma_plx_mas\tsigma_pm_ra_masyr\tsigma_pm_de_masyr\n\
266.4051\t-28.9362\t0\t0\t1.0\t12.0\t1.0\t0.8\t0\t\t\t\n";
        std::fs::write(&path, tsv).unwrap();
        let positions = catalog_positions(path.to_str().unwrap(), 10);
        let _ = std::fs::remove_file(&path);
        assert_eq!(positions, vec![(266.4051, -28.9362)]);
    }
}
