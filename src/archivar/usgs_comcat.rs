use super::text_table;

pub const COMP_RATE: u32 = 1;
pub const COMP_MAX: u32 = 1;

pub fn write_tsv(records: &[(f64, f64, u32)]) -> Option<String> {
    for &(t, _, comp) in records {
        if !(COMP_RATE..=COMP_MAX).contains(&comp) || !t.is_finite() {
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
        .any(|&(t, _, comp)| !(COMP_RATE..=COMP_MAX).contains(&comp) || !t.is_finite())
    {
        return None;
    }
    Some(rows)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_RATE => Some("usgs_comcat_m45_rate"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![
            (100_000_000.0, 105.0, COMP_RATE),
            (102_500_000.0, 470.0, COMP_RATE),
        ];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed, records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"X").is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n10\t1\t2\n").is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n10\t1\t0\n").is_none());
    }

    #[test]
    fn rejects_unknown_component() {
        assert!(write_tsv(&[(10.0, 1.0, COMP_MAX + 1)]).is_none());
        assert!(write_tsv(&[(10.0, 1.0, 0)]).is_none());
    }

    #[test]
    fn rejects_non_finite_time() {
        assert!(write_tsv(&[(f64::NAN, 1.0, COMP_RATE)]).is_none());
        assert!(write_tsv(&[(f64::INFINITY, 1.0, COMP_RATE)]).is_none());
    }

    #[test]
    fn component_name_maps_rate() {
        assert_eq!(component_name(COMP_RATE), Some("usgs_comcat_m45_rate"));
        assert_eq!(component_name(COMP_MAX + 1), None);
    }
}
