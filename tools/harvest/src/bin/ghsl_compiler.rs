use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::ghsl::{epoch_tdb, parse_raw, tile_url_from_rc};
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::tiff::parse_tiff;

const NETLOC: &str = "jeodpp.jrc.ec.europa.eu";
const URL: &str = "https://jeodpp.jrc.ec.europa.eu/ftp/jrc-opendata/GHSL/GHS_BUILT_S_GLOBE_R2023A/GHS_BUILT_S_E2020_GLOBE_R2023A_4326_3ss/V1-0/GHS_BUILT_S_E2020_GLOBE_R2023A_4326_3ss_V1_0.zip";
const FORMAT: &str = "ghsl_built_s";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn positional_source(args: &[String]) -> Option<String> {
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        if matches!(
            a.as_str(),
            "--tif" | "--netloc" | "--stride" | "--limit" | "--out" | "--tile"
        ) {
            i += 2;
            continue;
        }
        if a.starts_with("--") || a == "-h" {
            i += 1;
            continue;
        }
        return Some(a.clone());
    }
    None
}

fn parse_step(args: &[String], name: &str, default: usize) -> Result<usize, String> {
    match arg_value(args, name) {
        Some(v) => {
            let n = v
                .parse::<usize>()
                .map_err(|_| format!("{name} {v} carries no step"))?;
            if n == 0 {
                return Err(format!("{name} carries no positive step"));
            }
            Ok(n)
        }
        None => Ok(default),
    }
}

fn read_source_bytes(source: &str) -> Result<Vec<u8>, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        fetch_raw_bytes(source).ok_or_else(|| format!("{source}: fetch returned void"))
    } else {
        std::fs::read(source).map_err(|e| format!("read {source} returned void: {e}"))
    }
}

fn tile_sources(args: &[String]) -> Result<Vec<String>, String> {
    let mut urls = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--tile" {
            match args.get(i + 1).and_then(|v| tile_url_from_rc(v)) {
                Some(u) => urls.push(u),
                None => return Err("--tile carries no R<row>_C<col> cell".to_string()),
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    if let Some(path) = arg_value(args, "--tile-list") {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("read {path} returned void: {e}"))?;
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if l.starts_with("http") {
                urls.push(l.to_string());
            } else if let Some(u) = tile_url_from_rc(l) {
                urls.push(u);
            } else if std::path::Path::new(l).exists() {
                urls.push(l.to_string());
            } else {
                return Err(format!("{path}: {l} carries no tile cell or URL"));
            }
        }
    }
    if urls.is_empty() {
        return Err("the tiles directory carries no tile name".to_string());
    }
    Ok(urls)
}

fn run(args: &[String]) -> Result<(), String> {
    if arg_value(args, "--out").is_some() || arg_value(args, "--out-bin").is_some() {
        return Err(
            "--out refused: the raw GHSL GeoTIFF archive is the asset; no compiled derivative is written"
                .to_string(),
        );
    }
    let inspect_mode = args.iter().any(|a| a == "--inspect");
    let tiles_mode = args
        .iter()
        .any(|a| a == "--tiles" || a == "--tile" || a == "--tile-list");
    let stride = parse_step(args, "--stride", 1)?;
    let limit = parse_step(args, "--limit", usize::MAX)?;
    let t = epoch_tdb()?;
    let netloc = match arg_value(args, "--netloc") {
        Some(n) if !n.is_empty() => n,
        _ => NETLOC.to_string(),
    };
    let sources = if tiles_mode {
        tile_sources(args)?
    } else if let Some(path) = arg_value(args, "--tif") {
        vec![path]
    } else {
        let source = match positional_source(args) {
            Some(s) => s,
            None => URL.to_string(),
        };
        vec![source]
    };
    let mut total = 0usize;
    for source in &sources {
        let bytes = read_source_bytes(source)?;
        if inspect_mode {
            match parse_tiff(&bytes) {
                Some(img) => eprintln!(
                    "{source}: tif {}x{} bits {:?} samples {} compression {}",
                    img.width,
                    img.height,
                    img.bits_per_sample,
                    img.samples_per_pixel,
                    img.compression
                ),
                None => eprintln!("{source}: the TIFF arm reads no classic raster"),
            }
            continue;
        }
        let records = parse_raw(&bytes, t, stride, limit)?;
        total += records.len();
        let min = records.iter().map(|r| r.val).fold(f64::INFINITY, f64::min);
        let max = records
            .iter()
            .map(|r| r.val)
            .fold(f64::NEG_INFINITY, f64::max);
        eprintln!(
            "{source}: {} cells, built surface [{}, {}] m2, sha256 {} — raw GeoTIFF stays the asset",
            records.len(),
            min,
            max,
            sha256_hex(&bytes)
        );
    }
    if inspect_mode {
        return Ok(());
    }
    if total == 0 {
        return Err("no measured GHSL built-up cell left the read (0 honored)".to_string());
    }
    println!("compiler tools/harvest/src/bin/ghsl_compiler.rs");
    println!("format {FORMAT}");
    println!("unit m2");
    println!("netloc {netloc}");
    println!("cells {total}");
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!(
            "usage: ghsl_compiler [<zip-url|zip-path>] [--tif <path>] [--tiles] [--tile R_C] [--tile-list <path>] [--netloc <netloc>] [--stride N] [--limit N] [--inspect]"
        );
        eprintln!("  reads the JRC GHSL GHS-BUILT-S E2020 GLOBE R2023A 4326 3ss GeoTIFF");
        eprintln!("  unit: built square metres in the grid cell (GHSL Data Package 2023)");
        eprintln!("  epoch: the dataset's own year, 2020-01-01 TDB");
        eprintln!("  --inspect prints the raster's shape and geotransform and stops");
        eprintln!("  output: none — the raw GeoTIFF archive stays the asset");
        std::process::exit(1);
    }
    if let Err(msg) = run(&args) {
        eprintln!("ghsl_compiler: {msg}");
        std::process::exit(1);
    }
}
