use omegaflow::archivar::edgar::parse_raw;
use omegaflow::archivar::fetch_raw_bytes;

const NETLOC: &str = "jeodpp.jrc.ec.europa.eu";
const URL: &str = "https://jeodpp.jrc.ec.europa.eu/ftp/jrc-opendata/EDGAR/datasets/v81_FT2022_AP_new/SO2/TOTALS/flx_nc/v8.1_FT2022_AP_SO2_2022_TOTALS_flx_nc.zip";
const FORMAT: &str = "edgar_v81_so2_emission";
const COMPILER: &str = "tools/harvest/src/bin/edgar_so2_compiler.rs";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn load_source(args: &[String]) -> Result<(String, Vec<u8>), String> {
    if let Some(path) = arg_value(args, "--file").or_else(|| arg_value(args, "--nc")) {
        let bytes = std::fs::read(&path).map_err(|e| format!("read {path} returned void: {e}"))?;
        return Ok((path, bytes));
    }
    let url = match arg_value(args, "--url") {
        Some(value) => value,
        None => URL.to_string(),
    };
    let bytes = fetch_raw_bytes(&url).ok_or_else(|| format!("{url}: fetch void"))?;
    Ok((url, bytes))
}

fn run(args: &[String]) -> Result<(), String> {
    if arg_value(args, "--out").is_some() || arg_value(args, "--out-bin").is_some() {
        return Err(
            "--out refused: the raw EDGAR NetCDF zip is the asset; no compiled derivative is written"
                .to_string(),
        );
    }
    if has_flag(args, "--help") || has_flag(args, "-h") {
        eprintln!(
            "usage: edgar_so2_compiler [--file <zip|nc> | --nc <nc> | --url <zip-url>] [--netloc <netloc>] [--stat] [--inspect]"
        );
        eprintln!("  source: {URL}");
        eprintln!("  unit: kg m-2 s-1 (annual total flux, year 2022; no time dimension)");
        eprintln!("  output: none — the raw NetCDF archive stays the asset");
        return Ok(());
    }
    let (src, bytes) = load_source(args)?;
    let records = parse_raw(&bytes).map_err(|e| format!("{src}: {e}"))?;
    let finite_total = records.len();
    let min = records.iter().map(|r| r.val).fold(f64::INFINITY, f64::min);
    let max = records
        .iter()
        .map(|r| r.val)
        .fold(f64::NEG_INFINITY, f64::max);
    let sum: f64 = records.iter().map(|r| r.val).sum();
    eprintln!(
        "{src}: {} finite emission cells, min {min:e} max {max:e} sum {sum:e} — raw NetCDF stays the asset",
        finite_total
    );
    println!("compiler {COMPILER}");
    println!("format {FORMAT}");
    println!("units kg m-2 s-1");
    if has_flag(args, "--stat") {
        eprintln!("stat: {finite_total} cells in raw archive");
    }
    let _ = NETLOC;
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("edgar_so2_compiler: {msg}");
        std::process::exit(2);
    }
}
