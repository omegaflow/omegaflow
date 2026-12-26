use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::hadisst::parse_raw_with_stride;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;

const NETLOC: &str = "metoffice.gov.uk";
const URL: &str = "https://www.metoffice.gov.uk/hadobs/hadisst/data/HadISST_sst.nc.gz";
const DEFAULT_OUT: &str = "data/metoffice.gov.uk";
const ASSET_NAME: &str = "hadisst_sst.nc.gz";
const FORMAT: &str = "hadisst_sst";
const COMPILER: &str = "tools/harvest/src/bin/hadisst_compiler.rs";
const DEFAULT_STRIDE: usize = 1;
const TTL_SECONDS: u64 = 2_592_000;

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out_dir = match arg_value(args, "--out") {
        Some(v) => v,
        None => DEFAULT_OUT.to_string(),
    };
    let url = match arg_value(args, "--url") {
        Some(v) => v,
        None => URL.to_string(),
    };
    let stride = match arg_value(args, "--stride") {
        Some(v) => v
            .parse::<usize>()
            .map_err(|_| format!("--stride '{v}' is not a step"))?,
        None => DEFAULT_STRIDE,
    };
    if stride == 0 {
        return Err("--stride carries no positive sampling step".to_string());
    }
    let gz = fetch_raw_bytes(&url).ok_or_else(|| format!("{url}: fetch void"))?;
    let scan = parse_raw_with_stride(&gz, stride)
        .map_err(|e| format!("{url}: raw NetCDF reads void ({e})"))?;
    if scan.records.is_empty() {
        return Err(format!(
            "{url}: no measured SST cell left the harvest ({} sampled) — 0 honored",
            scan.sampled
        ));
    }
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("create {out_dir} returned {e}"))?;
    let path = format!("{out_dir}/{ASSET_NAME}");
    std::fs::write(&path, &gz).map_err(|e| format!("write {path} returned {e}"))?;
    eprintln!(
        "{path}: {} SST cells read from raw NetCDF ({} sampled, {} time steps, {}x{} grid stride {stride}), sha256 {}",
        scan.records.len(),
        scan.sampled,
        scan.nt,
        scan.nlat,
        scan.nlon,
        sha256_hex(&gz)
    );
    println!("url local/{NETLOC}/{ASSET_NAME}");
    println!("format {FORMAT}");
    println!("origin {url}");
    println!("compiler {COMPILER}");
    println!("ttl {TTL_SECONDS}");
    println!("field {FORMAT} {FORMAT} exponential-decay thermal C {TTL_SECONDS} 0.0 0.0");
    println!("sha256 {}", sha256_hex(&gz));
    if ci_mode && !keep_local(NETLOC, &path) {
        return Err(format!("{path}: CDN upload did not reach the release"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("hadisst_compiler: {msg}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omegaflow::archivar::hadisst::parse_raw;

    const GZ_FIXTURE: &[u8] = &[
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn empty_gzip_stream_is_refused_as_netcdf() {
        let args = vec!["--stride".to_string(), "0".to_string()];
        assert!(run(&args).unwrap_err().contains("positive"));
        assert!(parse_raw(GZ_FIXTURE).is_none());
    }
}
