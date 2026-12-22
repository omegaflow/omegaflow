use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::noaa_nodd::csv_fields;
use omegaflow::cdn::keep_local;
use omegaflow::inflate::gunzip;
use std::io::Write;

const DEFAULT_URL: &str =
    "https://xmmssc.irap.omp.eu/Catalogue/4XMM-DR14/4XMM_slim_DR14cat_v1.0.csv.gz";
const NETLOC: &str = "xmmssc.irap.omp.eu";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_csv(text: &str) -> Vec<String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return Vec::new();
    };
    let header: Vec<String> = csv_fields(header_line)
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let col = |name: &str| header.iter().position(|h| h == name);
    let (Some(i_ra), Some(i_dec), Some(i_flux)) =
        (col("sc_ra"), col("sc_dec"), col("sc_ep_8_flux"))
    else {
        eprintln!("xmm: required columns sc_ra/sc_dec/sc_ep_8_flux are absent");
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in lines {
        let cells = csv_fields(line);
        let Some(ra_s) = cells.get(i_ra).map(|s| s.trim()) else {
            continue;
        };
        let Some(dec_s) = cells.get(i_dec).map(|s| s.trim()) else {
            continue;
        };
        let Some(flux_s) = cells.get(i_flux).map(|s| s.trim()) else {
            continue;
        };
        let Ok(ra) = ra_s.parse::<f64>() else {
            continue;
        };
        let Ok(dec) = dec_s.parse::<f64>() else {
            continue;
        };
        let Ok(flux) = flux_s.parse::<f64>() else {
            continue;
        };
        if !ra.is_finite() || !dec.is_finite() || !flux.is_finite() {
            continue;
        }
        rows.push(format!(
            "{{\"ra\":{},\"dec\":{},\"xmm_4xmm_flux_ergcm2s\":{}}}",
            ra_s, dec_s, flux_s
        ));
    }
    rows
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let source = match arg_value(&args, "--url") {
        Some(v) => v,
        None => DEFAULT_URL.to_string(),
    };
    let out = match arg_value(&args, "--out") {
        Some(p) => p,
        None => {
            eprintln!("--out <path> required");
            std::process::exit(1);
        }
    };
    let raw = if source.starts_with("http://") || source.starts_with("https://") {
        match fetch_raw_bytes(&source) {
            Some(b) => b,
            None => {
                eprintln!("{source}: fetch void — the bin stays unwritten");
                std::process::exit(1);
            }
        }
    } else {
        match std::fs::read(&source) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("read {source}: {e}");
                std::process::exit(1);
            }
        }
    };
    let bytes = if raw.starts_with(&[0x1f, 0x8b]) {
        match gunzip(&raw) {
            Some(b) => b,
            None => {
                eprintln!("{source}: gzip read void — the bin stays unwritten");
                std::process::exit(1);
            }
        }
    } else {
        raw
    };
    let text = String::from_utf8_lossy(&bytes);
    let rows = parse_csv(&text);
    if rows.is_empty() {
        eprintln!("xmm: no measured rows — the bin stays unwritten");
        std::process::exit(1);
    }
    let mut buf = String::from("[");
    for (k, r) in rows.iter().enumerate() {
        if k > 0 {
            buf.push(',');
        }
        buf.push_str(r);
    }
    buf.push(']');
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::File::create(&out) {
        Ok(mut f) => {
            if let Err(err) = f.write_all(buf.as_bytes()) {
                eprintln!("write {out}: {err}");
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("write {out} returned void: {e}");
            std::process::exit(1);
        }
    }
    eprintln!("xmm: {} rows -> {out} ({} B)", rows.len(), buf.len());
    if args.iter().any(|a| a == "--ci-mode") && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::parse_csv;
    #[test]
    fn maps_slim_dr14_columns() {
        let text = "srcid,sc_ra,sc_dec,sc_ep_8_flux\n1,10.5,-2.25,3.5e-13\n2,11.0,4.0,\n";
        let rows = parse_csv(text);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0],
            "{\"ra\":10.5,\"dec\":-2.25,\"xmm_4xmm_flux_ergcm2s\":3.5e-13}"
        );
    }
}
