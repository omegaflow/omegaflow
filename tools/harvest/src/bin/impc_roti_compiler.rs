use omegaflow::archivar::cdaweb_roti::parse_impc_records;
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;

const NETLOC: &str = "data.impc.dlr.de";
const SOURCE_URL: &str = "https://data.impc.dlr.de/roti/DLR_GNSS_GCG_L3_ROTI-MAX_NC_GLOBAL/latest/DLR_GNSS_GCG_L3_ROTI-MAX_NC_GLOBAL_latest_D.json";
const COMPILER: &str = "tools/harvest/src/bin/impc_roti_compiler.rs";
const DEFAULT_OUT: &str = "impc_roti.json";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn emit_records(
    records: &[omegaflow::archivar::cdaweb_roti::CdawebRotiRecord],
    raw: &[u8],
    out: &str,
    origin: &str,
) {
    if records.is_empty() {
        eprintln!("no records — the JSON stays unwritten (0 honored)");
        std::process::exit(1);
    }
    if let Err(e) = std::fs::write(out, raw) {
        eprintln!("write {out} returned void: {e}");
        std::process::exit(1);
    }
    let t_min = records
        .iter()
        .map(|r| r.t_unix)
        .fold(f64::INFINITY, f64::min);
    let t_max = records
        .iter()
        .map(|r| r.t_unix)
        .fold(f64::NEG_INFINITY, f64::max);
    let v_min = records
        .iter()
        .map(|r| r.roti_tecu_min)
        .fold(f64::INFINITY, f64::min);
    let v_max = records
        .iter()
        .map(|r| r.roti_tecu_min)
        .fold(f64::NEG_INFINITY, f64::max);
    eprintln!(
        "{out}: {} records, ROTI [{}, {}] TECU/min, t [{}, {}] unix",
        records.len(),
        v_min,
        v_max,
        t_min,
        t_max
    );
    eprintln!("  raw JSON {} bytes, sha256 {}", raw.len(), sha256_hex(raw));
    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{NETLOC}/{out_name}");
    println!("origin {origin}");
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(raw));
    println!("format impc_roti");
    println!("ttl 3600");
    println!(
        "quantity impc_roti_tecu_min impc_roti_tecu_min inverse-square scale TECU/min 60 0.0 0.0"
    );
}

fn compile_url(url: &str, out: &str) {
    let Some(bytes) = fetch_raw_bytes(url) else {
        eprintln!("{url}: the file stays unfetched");
        std::process::exit(1);
    };
    let Some(records) = parse_impc_records(&bytes) else {
        eprintln!("{url}: metadata or grid absent — the JSON stays unwritten (0 honored)");
        std::process::exit(1);
    };
    emit_records(&records, &bytes, out, url);
}

fn compile_file(path: &str, out: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    let Some(records) = parse_impc_records(&bytes) else {
        eprintln!("{path}: metadata or grid absent — the JSON stays unwritten (0 honored)");
        std::process::exit(1);
    };
    emit_records(&records, &bytes, out, path);
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(p) => p,
        None => DEFAULT_OUT.to_string(),
    };
    if let Some(path) = arg_value(&args, "--file") {
        compile_file(&path, &out);
    } else if let Some(url) = arg_value(&args, "--url") {
        compile_url(&url, &out);
    } else {
        compile_url(SOURCE_URL, &out);
    }
    if ci_mode && !omegaflow::cdn::keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_json_grid_preserves_centres_and_values() {
        let json = r#"{
            "metadata": {
                "spatial_coverage": {
                    "min_lat": -2.0, "max_lat": 2.0, "delta_lat": 2.0,
                    "min_lon": 0.0, "max_lon": 4.0, "delta_lon": 2.0
                },
                "temporal_coverage": {"start_time": "2022-12-01T00:00:00Z"}
            },
            "data": [[1.5, 0.0], [2.5, 4.0]]
        }"#;
        let records = parse_impc_records(json.as_bytes()).expect("raw JSON parses");
        assert_eq!(records.len(), 4);
        assert_eq!(records[0].lat, -1.0);
        assert_eq!(records[0].lon, 1.0);
        assert_eq!(records[0].t_unix, 1_669_852_800.0);
        assert_eq!(records[0].roti_tecu_min, 1.5);
        assert!(parse_impc_records(b"CRTI").is_none());
        assert!(parse_impc_records(b"XXXX").is_none());
    }
}
