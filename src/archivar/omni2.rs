use super::text_table;

pub const COMP_V1800: u32 = 1;
pub const COMP_N1800: u32 = 2;
pub const COMP_T1800: u32 = 3;
pub const COMP_BX: u32 = 4;
pub const COMP_BY: u32 = 5;
pub const COMP_BZ: u32 = 6;
pub const COMP_PRESSURE: u32 = 7;
pub const COMP_AE: u32 = 8;
pub const COMP_AL: u32 = 9;
pub const COMP_AU: u32 = 10;
pub const COMP_SYMH: u32 = 11;
pub const COMP_DST: u32 = 12;
pub const COMP_MAX: u32 = 12;

pub fn write_tsv(records: &[(f64, f64, u32)]) -> Option<String> {
    for &(_, _, comp) in records {
        if !(COMP_V1800..=COMP_MAX).contains(&comp) {
            return None;
        }
    }
    text_table::write_series(records)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rows = text_table::parse_series(text)?;
    if rows
        .iter()
        .any(|&(_, _, comp)| !(COMP_V1800..=COMP_MAX).contains(&comp))
    {
        return None;
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![
            (-220_000_000.0, 421.0, COMP_V1800),
            (10.0, 7.3, COMP_N1800),
            (10.0, 88_000.0, COMP_T1800),
            (20.0, -3.2, COMP_BX),
            (20.0, 0.4, COMP_BY),
            (20.0, -12.5, COMP_BZ),
            (30.0, 1.41, COMP_PRESSURE),
        ];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed, records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"X").is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n10\t1\t13\n").is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n10\t1\t0\n").is_none());
    }

    #[test]
    fn rejects_unknown_component() {
        assert!(write_tsv(&[(10.0, 1.0, COMP_MAX + 1)]).is_none());
        assert!(write_tsv(&[(10.0, 1.0, 0)]).is_none());
    }
}
