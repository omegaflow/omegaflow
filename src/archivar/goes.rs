use crate::archivar::series_tsv;

pub const COMP_XRSA: u32 = 1;
pub const COMP_XRSB: u32 = 2;

pub fn parse_tsv(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let rows = series_tsv::parse_triples(text)?;
    if rows
        .iter()
        .any(|(_, _, comp)| *comp != COMP_XRSA && *comp != COMP_XRSB)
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
            (10.0, 2.5e-6, COMP_XRSA),
            (10.0, 3.5e-7, COMP_XRSB),
            (20.0, 3.0e-6, COMP_XRSA),
        ];
        let text = series_tsv::write_triples(&records).unwrap();
        assert_eq!(parse_tsv(&text), Some(records));
    }

    #[test]
    fn rejects_foreign_bytes() {
        assert!(parse_tsv("X").is_none());
    }

    #[test]
    fn rejects_unknown_component() {
        let text = series_tsv::write_triples(&[(10.0, 1.0, 7)]).unwrap();
        assert!(parse_tsv(&text).is_none());
    }
}
