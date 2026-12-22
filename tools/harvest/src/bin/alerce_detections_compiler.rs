use omegaflow::archivar::alerce_ztf::{COLUMN_NAMES, MAGIC};
use omegaflow::archivar::{JsonVal, parse_json, scalar_of};
use omegaflow::cdn::keep_local;
use omegaflow_harvest::table::{Table, arg_or, emit, has_flag, load_source, stat};

const NETLOC: &str = "api.alerce.online";
const FORMAT: &str = "alerce_ztf";
const COMPILER: &str = "tools/harvest/src/bin/alerce_detections_compiler.rs";
const DEFAULT_URL: &str = "https://api.alerce.online/ztf/v1/objects/ZTF20acigmel/detections";
const DEFAULT_OUT: &str = "alerce_ztf_detections.bin";

fn nullable_num(row: &JsonVal, key: &str) -> Option<f64> {
    match row {
        JsonVal::Obj(map) => map.get(key).and_then(scalar_of).filter(|v| v.is_finite()),
        _ => None,
    }
}

fn parse_table(bytes: &[u8]) -> Option<Table> {
    let body = std::str::from_utf8(bytes).ok()?;
    let JsonVal::Arr(rows) = parse_json(body)? else {
        return None;
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let JsonVal::Obj(_) = row else {
            continue;
        };
        let (Some(ra), Some(dec), Some(mjd)) = (
            nullable_num(row, "ra"),
            nullable_num(row, "dec"),
            nullable_num(row, "mjd"),
        ) else {
            continue;
        };
        if !(0.0..=360.0).contains(&ra) || !(-90.0..=90.0).contains(&dec) {
            continue;
        }
        let magpsf = nullable_num(row, "magpsf");
        let magap = nullable_num(row, "magap");
        out.push(vec![Some(ra), Some(dec), Some(mjd), magpsf, magap]);
    }
    Some(Table {
        names: COLUMN_NAMES.iter().map(|s| (*s).to_string()).collect(),
        rows: out,
    })
}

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
    let Some(table) = parse_table(&bytes) else {
        eprintln!(
            "{src}: {} B carry no detection array — absent (0 honored)",
            bytes.len()
        );
        std::process::exit(1);
    };
    if has_flag(&args, "--stat") {
        stat(&src, &table);
        return;
    }
    let out = arg_or(&args, "--out", DEFAULT_OUT);
    let netloc = arg_or(&args, "--netloc", NETLOC);
    if !emit(&src, &out, &table, MAGIC, &netloc, FORMAT, COMPILER) {
        std::process::exit(1);
    }
    if has_flag(&args, "--ci-mode") && !keep_local(&netloc, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omegaflow::archivar::alerce_ztf::parse_bin;

    const BODY: &str = r#"[
        {"mjd":59134.17086810013,"fid":2,"magpsf":20.4959,"magap":20.4162,"ra":335.0084159,"dec":-2.8403368},
        {"mjd":59134.227939799894,"fid":1,"magpsf":19.68048,"magap":null,"ra":335.0083128,"dec":-2.84042},
        {"mjd":59134.3,"magpsf":19.1,"magap":19.2,"ra":null,"dec":-2.8403},
        {"mjd":59134.4,"magpsf":19.1,"magap":19.2,"ra":400.0,"dec":-2.8403}
    ]"#;

    #[test]
    fn detections_keep_absent_magnitudes_and_drop_rows_without_position() {
        let table = parse_table(BODY.as_bytes()).expect("array parses");
        assert_eq!(table.names, COLUMN_NAMES);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0][3], Some(20.4959));
        assert_eq!(table.rows[0][4], Some(20.4162));
        assert_eq!(table.rows[1][3], Some(19.68048));
        assert_eq!(table.rows[1][4], None);
    }

    #[test]
    fn table_roundtrips_through_the_reader() {
        let table = parse_table(BODY.as_bytes()).expect("array parses");
        let bytes = omegaflow_harvest::table::write_bin(MAGIC, &table);
        assert_eq!(
            omegaflow_harvest::table::parse_bin(MAGIC, &bytes),
            Some(table.clone())
        );
        let parsed = parse_bin(&bytes).expect("reader parses the compiler output");
        assert_eq!(parsed.names, table.names);
        assert_eq!(parsed.rows, table.rows);
    }

    #[test]
    fn non_array_bodies_are_refused() {
        assert!(parse_table(b"{}").is_none());
        assert!(parse_table(b"not json").is_none());
        assert!(parse_table(b"[]").is_some_and(|t| t.rows.is_empty()));
    }
}
