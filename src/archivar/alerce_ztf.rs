use crate::archivar::json::{JsonVal, parse_json as parse_json_value, scalar_of};
use crate::lsk::LeapSeconds;

pub const COLUMN_NAMES: [&str; 5] = ["ra", "dec", "mjd", "magpsf", "magap"];
pub const RA_NAMES: &[&str] = &["ra", "right ascension"];
pub const DEC_NAMES: &[&str] = &["dec", "decl", "declination"];
pub const MJD_NAMES: &[&str] = &["mjd", "mjd_utc"];

pub const FIELD_SPECS: [(&str, &str); 2] = [
    ("magpsf", "alerce_ztf_detection_magpsf"),
    ("magap", "alerce_ztf_detection_magap"),
];

const MJD_UNIX_EPOCH: f64 = 40587.0;
const SECS_PER_DAY: f64 = 86400.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Table {
    pub names: Vec<String>,
    pub rows: Vec<Vec<Option<f64>>>,
}

pub fn column_index(names: &[String], wanted: &[&str]) -> Option<usize> {
    names.iter().position(|name| {
        let n = name.trim();
        wanted.iter().any(|w| n.eq_ignore_ascii_case(w))
    })
}

pub fn field_name_for_column(column: &str) -> Option<&'static str> {
    FIELD_SPECS
        .iter()
        .find(|(col, _)| col.eq_ignore_ascii_case(column.trim()))
        .map(|(_, field)| *field)
}

pub fn mjd_to_tdb(mjd: f64, lsk: &LeapSeconds) -> Option<f64> {
    if !mjd.is_finite() {
        return None;
    }
    lsk.unix_to_tdb((mjd - MJD_UNIX_EPOCH) * SECS_PER_DAY)
}

fn nullable_num(row: &JsonVal, key: &str) -> Option<f64> {
    match row {
        JsonVal::Obj(map) => map.get(key).and_then(scalar_of).filter(|v| v.is_finite()),
        _ => None,
    }
}

pub fn parse_json(bytes: &[u8]) -> Option<Table> {
    let body = std::str::from_utf8(bytes).ok()?;
    let JsonVal::Arr(rows) = parse_json_value(body)? else {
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

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"[
        {"mjd":59134.17086810013,"fid":2,"magpsf":20.4959,"magap":20.4162,"ra":335.0084159,"dec":-2.8403368},
        {"mjd":59134.227939799894,"fid":1,"magpsf":19.68048,"magap":null,"ra":335.0083128,"dec":-2.84042},
        {"mjd":59134.3,"magpsf":19.1,"magap":19.2,"ra":null,"dec":-2.8403}
    ]"#;

    #[test]
    fn raw_json_preserves_absence() {
        let t = parse_json(BODY.as_bytes()).expect("raw JSON parses");
        assert_eq!(t.names, COLUMN_NAMES);
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0][3], Some(20.4959));
        assert_eq!(t.rows[1][4], None);
    }

    #[test]
    fn parse_json_rejects_foreign_or_non_array() {
        assert!(parse_json(b"").is_none());
        assert!(parse_json(b"{}").is_none());
        assert!(parse_json(b"not json").is_none());
    }

    #[test]
    fn mjd_to_tdb_reproduces_the_erfa_dtdb_reference() {
        let lsk = crate::archivar::embedded_lsk().expect("embedded leap-second kernel");
        let tdb = mjd_to_tdb(58849.0, &lsk).expect("2020 resolves");
        assert!(
            (tdb - 631_108_869.183_898_7).abs() < 1e-5,
            "ERFA eraDtdb TDB at MJD 58849: got {tdb:.9}"
        );
    }

    #[test]
    fn detection_columns_map_to_register_fields() {
        assert_eq!(
            field_name_for_column("magpsf"),
            Some("alerce_ztf_detection_magpsf")
        );
        assert_eq!(
            field_name_for_column("MAGAP"),
            Some("alerce_ztf_detection_magap")
        );
        assert_eq!(field_name_for_column("ra"), None);
    }

    #[test]
    fn column_index_reads_ra_dec_and_mjd_by_name() {
        let names = vec![
            "name".to_string(),
            "RA".to_string(),
            "declination".to_string(),
            "MJD".to_string(),
        ];
        assert_eq!(column_index(&names, RA_NAMES), Some(1));
        assert_eq!(column_index(&names, DEC_NAMES), Some(2));
        assert_eq!(column_index(&names, MJD_NAMES), Some(3));
        assert_eq!(column_index(&names, &["flux"]), None);
    }
}
