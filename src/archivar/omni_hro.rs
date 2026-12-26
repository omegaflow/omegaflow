use super::text_table;

pub const COMP_IMF_F: u32 = 1;
pub const COMP_IMF_BX_GSE: u32 = 2;
pub const COMP_IMF_BY_GSM: u32 = 3;
pub const COMP_IMF_BZ_GSM: u32 = 4;
pub const COMP_SW_FLOW_SPEED: u32 = 5;
pub const COMP_SW_DENSITY: u32 = 6;
pub const COMP_SW_TEMP: u32 = 7;
pub const COMP_SW_PRESSURE: u32 = 8;
pub const COMP_MAX: u32 = 8;

pub fn write_tsv(records: &[(f64, f64, u32)]) -> Option<String> {
    for &(_, _, comp) in records {
        if !(COMP_IMF_F..=COMP_MAX).contains(&comp) {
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
        .any(|&(_, _, comp)| !(COMP_IMF_F..=COMP_MAX).contains(&comp))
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
            (-220_000_000.0, 4.9, COMP_IMF_F),
            (10.0, -3.2, COMP_IMF_BX_GSE),
            (20.0, 2.9, COMP_IMF_BY_GSM),
            (20.0, -12.5, COMP_IMF_BZ_GSM),
            (30.0, 421.0, COMP_SW_FLOW_SPEED),
            (30.0, 6.3, COMP_SW_DENSITY),
            (30.0, 44_793.0, COMP_SW_TEMP),
            (30.0, 1.41, COMP_SW_PRESSURE),
        ];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed, records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"X").is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n10\t1\t9\n").is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n10\t1\t0\n").is_none());
    }

    #[test]
    fn rejects_unknown_component() {
        assert!(write_tsv(&[(10.0, 1.0, COMP_MAX + 1)]).is_none());
        assert!(write_tsv(&[(10.0, 1.0, 0)]).is_none());
    }
}
