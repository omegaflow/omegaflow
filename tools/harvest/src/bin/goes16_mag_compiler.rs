use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::goes16_mag;
use omegaflow::cdn::keep_local;

const NETLOC: &str = "cdaweb.gsfc.nasa.gov";
const FRAMES: [&str; 3] = ["gsm", "gse", "eci"];

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn dataset_name(frame: &str) -> Option<String> {
    if FRAMES.contains(&frame) {
        Some(format!("b_{frame}"))
    } else {
        None
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let frame = match arg_value(&args, "--frame") {
        Some(v) => v,
        None => "gsm".to_string(),
    };
    let Some(dataset) = dataset_name(&frame) else {
        eprintln!("--frame gsm|gse|eci");
        std::process::exit(2);
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => format!("data/{NETLOC}/goes16_mag.nc"),
    };
    let (bytes, source) = match arg_value(&args, "--input") {
        Some(path) => match std::fs::read(&path) {
            Ok(b) => (b, path),
            Err(e) => {
                eprintln!("read {path} returned void: {e}");
                std::process::exit(1);
            }
        },
        None => match arg_value(&args, "--url") {
            Some(url) => match fetch_raw_bytes(&url) {
                Some(b) => (b, url),
                None => {
                    eprintln!("{url}: fetch void — the raw NetCDF stays unwritten (0 honored)");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("--input <file.nc> or --url <url> required");
                std::process::exit(2);
            }
        },
    };
    let Some(records) = goes16_mag::parse_netcdf(&bytes, &dataset) else {
        eprintln!("{source}: {dataset} does not parse — raw NetCDF stays unwritten");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &bytes).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    let first = records[0].t_tdb;
    let last = records[records.len() - 1].t_tdb;
    eprintln!(
        "{out}: {} {dataset} vectors in raw NetCDF (tdb {first:.1}..{last:.1}), {} B",
        records.len(),
        bytes.len()
    );
    if let Some(orbit) = goes16_mag::parse_orbit(&bytes) {
        eprintln!("{source}: {} orbit positions in raw NetCDF", orbit.len());
    }
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dataset_name_reads_the_measured_frames() {
        assert_eq!(dataset_name("gsm").as_deref(), Some("b_gsm"));
        assert_eq!(dataset_name("gse").as_deref(), Some("b_gse"));
        assert_eq!(dataset_name("eci").as_deref(), Some("b_eci"));
        assert_eq!(dataset_name("sensor"), None);
    }

    #[test]
    fn foreign_netcdf_is_void() {
        assert!(goes16_mag::parse_netcdf(b"XXXX", "b_gsm").is_none());
    }
}
