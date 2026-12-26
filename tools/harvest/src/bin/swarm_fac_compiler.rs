use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::swarm_fac;
use omegaflow::cdf::CdfFile;
use omegaflow::cdn::keep_local;

const NETLOC: &str = "isdc-data.gfz.de";
const OUT_PATH: &str = "swarm_fac.cdf";
const COMPILER: &str = "tools/harvest/src/bin/swarm_fac_compiler.rs";
const TTL: f64 = 86400.0;
const ANCHOR: &str = "query earth frame=earth_center lat_key=lat lon_key=lon alt_key=r_km alt_unit=km time_key=t_unix datum=earth_center time_scale=UTC";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn type_name(t: u32) -> &'static str {
    match t {
        1 => "CDF_INT1",
        2 => "CDF_INT2",
        4 => "CDF_INT4",
        8 => "CDF_INT8",
        11 => "CDF_UINT1",
        12 => "CDF_UINT2",
        14 => "CDF_UINT4",
        21 => "CDF_REAL4",
        22 => "CDF_REAL8",
        31 => "CDF_EPOCH",
        32 => "CDF_EPOCH16",
        33 => "CDF_TIME_TT2000",
        41 => "CDF_BYTE",
        44 => "CDF_FLOAT",
        45 => "CDF_DOUBLE",
        51 => "CDF_CHAR",
        52 => "CDF_UCHAR",
        _ => "unknown",
    }
}

fn probe(path: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    let file = match CdfFile::parse(&bytes) {
        Ok(f) => f,
        Err(note) => {
            eprintln!("{path}: {:?}", note);
            std::process::exit(1);
        }
    };
    eprintln!(
        "{}: CDF {}.{}.{} encoding {} majority {} {} zVariables",
        path,
        file.version.0,
        file.version.1,
        file.version.2,
        file.encoding,
        file.majority,
        file.vars.len(),
    );
    for var in &file.vars {
        eprintln!(
            "  var {} {} {} x{} dims {:?} record_vary {} max_rec {}",
            var.var_num,
            var.name,
            type_name(var.data_type),
            var.num_elements,
            var.dim_sizes,
            var.record_vary,
            var.max_rec,
        );
    }
}

fn emit(bytes: &[u8], out: &str, source: Option<&str>) {
    let label = match source {
        Some(s) => s,
        None => out,
    };
    let records = match swarm_fac::parse_records(bytes) {
        Some(r) => r,
        None => {
            eprintln!(
                "{label}: CDF carries no valid Swarm FAC record — the raw CDF stays unwritten (0 honored)"
            );
            std::process::exit(1);
        }
    };
    if let Some(parent) = std::path::Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(out, bytes).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    let series = swarm_fac::parse_series(bytes).expect("raw CDF series");
    let fac_min = records
        .iter()
        .map(|r| r.fac_uam2)
        .fold(f64::INFINITY, f64::min);
    let fac_max = records
        .iter()
        .map(|r| r.fac_uam2)
        .fold(f64::NEG_INFINITY, f64::max);
    let r_min = records.iter().map(|r| r.r_km).fold(f64::INFINITY, f64::min);
    let r_max = records
        .iter()
        .map(|r| r.r_km)
        .fold(f64::NEG_INFINITY, f64::max);
    eprintln!(
        "{out}: {} records, FAC [{}, {}] uA/m2, r [{}, {}] km, {} series points, {} B, sha256 {}",
        records.len(),
        fac_min,
        fac_max,
        r_min,
        r_max,
        series.len(),
        bytes.len(),
        sha256_hex(bytes)
    );

    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{NETLOC}/{out_name}");
    if let Some(src) = source {
        println!("origin {src}");
    }
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(bytes));
    println!("format swarm_fac");
    println!("ttl {}", TTL as u64);
    println!("{ANCHOR}");
    println!("cmap .");
    println!("lat Latitude");
    println!("lon Longitude");
    println!(
        "field swarm_fac_uam2 swarm_fac_uam2 inverse-square electric uA/m2 {} 0.0 0.0",
        TTL as u64
    );
}

fn compile_file(path: &str, out: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    emit(&bytes, out, None);
}

fn compile_url(url: &str, out: &str) {
    let Some(bytes) = fetch_raw_bytes(url) else {
        eprintln!("{url}: fetch void — the raw CDF stays unwritten (0 honored)");
        std::process::exit(1);
    };
    emit(&bytes, out, Some(url));
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(path) = arg_value(&args, "--probe") {
        probe(&path);
        return;
    }
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => OUT_PATH.to_string(),
    };
    if let Some(url) = arg_value(&args, "--url") {
        compile_url(&url, &out);
    } else if let Some(path) = arg_value(&args, "--file").or_else(|| arg_value(&args, "--input")) {
        compile_file(&path, &out);
    } else {
        eprintln!(
            "usage: swarm_fac_compiler --probe <cdf> | --file <cdf> | --url <cdf> [--out <cdf>] [--ci-mode]"
        );
        std::process::exit(2);
    }
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_cdf_reader_rejects_foreign_bytes() {
        assert!(swarm_fac::parse_series(b"SWFC").is_none());
        assert!(swarm_fac::parse_series(b"XXXX").is_none());
    }

    #[test]
    fn the_block_carries_the_measured_orbit_address() {
        let block = format!(
            "url https://example.org/swarm_fac.cdf\n\
             terms CC-BY-4.0 https://earth.esa.int/eogateway/catalog/swarm-level-2-daily\n\
             ttl 86400\n\
             {ANCHOR}\n\
             field swarm_fac_uam2 field_aligned_current_density uA/m2 source_column=5 alt_offset=0.0\n"
        );
        let blocks = omegaflow::archivar::parse_source_blocks(&block).expect("the block parses");
        assert!(matches!(
            &blocks[0].position,
            omegaflow::archivar::SourcePosition::Moving { lat_key, lon_key }
                if lat_key == "lat" && lon_key == "lon"
        ));
        assert_eq!(blocks[0].alt_key.as_deref(), Some("r_km"));
        assert_eq!(blocks[0].time_key.as_deref(), Some("t_unix"));
        assert_eq!(blocks[0].datum.as_deref(), Some("earth_center"));
        omegaflow::archivar::validate_source_blocks(&blocks).expect("the block validates");
    }
}
