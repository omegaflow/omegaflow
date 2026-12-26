use omegaflow::archivar::alerce_ztf;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;
use omegaflow_harvest::table::{arg_or, has_flag, load_source};

const NETLOC: &str = "api.alerce.online";
const FORMAT: &str = "alerce_ztf";
const COMPILER: &str = "tools/harvest/src/bin/alerce_detections_compiler.rs";
const DEFAULT_URL: &str = "https://api.alerce.online/ztf/v1/objects/ZTF20acigmel/detections";
const DEFAULT_OUT: &str = "alerce_ztf_detections.json";

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if has_flag(&args, "--selftest") {
        eprintln!(
            "alerce_detections_compiler: no fixture — the reader is measured against the live API"
        );
        return;
    }
    let Some((src, bytes)) = load_source(&args, DEFAULT_URL) else {
        std::process::exit(1);
    };
    let Some(table) = alerce_ztf::parse_json(&bytes) else {
        eprintln!(
            "{src}: {} B carry no detection array — absent (0 honored)",
            bytes.len()
        );
        std::process::exit(1);
    };
    if has_flag(&args, "--stat") {
        eprintln!("{src}: {} data row(s)", table.rows.len());
        for (j, name) in table.names.iter().enumerate() {
            let present = table.rows.iter().filter(|r| r[j].is_some()).count();
            eprintln!("  {name}: {present} value(s)");
        }
        return;
    }
    let out = arg_or(&args, "--out", DEFAULT_OUT);
    let netloc = arg_or(&args, "--netloc", NETLOC);
    if let Some(parent) = std::path::Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &bytes).is_err() {
        eprintln!("{out}: write returned void");
        std::process::exit(1);
    }
    let out_name = match std::path::Path::new(&out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{netloc}/{out_name}");
    println!("origin {src}");
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(&bytes));
    println!("format {FORMAT}");
    if has_flag(&args, "--ci-mode") && !keep_local(&netloc, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"[
        {"mjd":59134.17086810013,"fid":2,"magpsf":20.4959,"magap":20.4162,"ra":335.0084159,"dec":-2.8403368},
        {"mjd":59134.227939799894,"fid":1,"magpsf":19.68048,"magap":null,"ra":335.0083128,"dec":-2.84042},
        {"mjd":59134.3,"magpsf":19.1,"magap":19.2,"ra":null,"dec":-2.8403},
        {"mjd":59134.4,"magpsf":19.1,"magap":19.2,"ra":400.0,"dec":-2.8403}
    ]"#;

    #[test]
    fn detections_keep_absent_magnitudes_and_drop_rows_without_position() {
        let table = alerce_ztf::parse_json(BODY.as_bytes()).expect("array parses");
        assert_eq!(table.names, alerce_ztf::COLUMN_NAMES);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0][3], Some(20.4959));
        assert_eq!(table.rows[0][4], Some(20.4162));
        assert_eq!(table.rows[1][3], Some(19.68048));
        assert_eq!(table.rows[1][4], None);
    }

    #[test]
    fn non_array_bodies_are_refused() {
        assert!(alerce_ztf::parse_json(b"{}").is_none());
        assert!(alerce_ztf::parse_json(b"not json").is_none());
        assert!(alerce_ztf::parse_json(b"[]").is_some_and(|t| t.rows.is_empty()));
    }
}
