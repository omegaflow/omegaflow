use super::text_table;

pub const COMP_FRONT: u32 = 1;
pub const COMP_SIDE: u32 = 2;
pub const COMP_COMBINED: u32 = 3;

pub fn write_tsv(records: &[(f64, f64, u32)]) -> Option<String> {
    for &(t, v, c) in records {
        if !(COMP_FRONT..=COMP_COMBINED).contains(&c) || !t.is_finite() || !v.is_finite() {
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
        .any(|&(t, v, c)| !(COMP_FRONT..=COMP_COMBINED).contains(&c) || !t.is_finite() || !v.is_finite())
    {
        return None;
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_keeps_the_camera_channel() {
        let records = [(1.0, -0.108827, COMP_COMBINED), (2.0, 0.21, COMP_SIDE)];
        let text = write_tsv(&records).unwrap();
        let r = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].2, COMP_COMBINED);
        assert!((r[0].1 + 0.108827).abs() < 1e-12);
    }

    #[test]
    fn short_and_bad_camera_are_refused() {
        assert!(parse_tsv(b"HMI1").is_none());
        assert!(write_tsv(&[(1.0, 0.2, 7)]).is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n1\t0.2\t7\n").is_none());
    }
}
