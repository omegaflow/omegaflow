use crate::archivar::series_tsv;

pub const COMP_INC: u32 = 0;
pub const COMP_OCP: u32 = 1;
pub const COMP_SCP: u32 = 2;

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let rows = series_tsv::parse_triples(text)?;
    if rows.iter().any(|(_, _, comp)| *comp > COMP_SCP) {
        return None;
    }
    Some(rows)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_INC => Some("venus_radar_inc_deg"),
        COMP_OCP => Some("venus_radar_ocp"),
        COMP_SCP => Some("venus_radar_scp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![
            (1.0, 45.5, COMP_INC),
            (1.0, 0.032, COMP_OCP),
            (1.0, 0.011, COMP_SCP),
        ];
        let text = series_tsv::write_triples(&records).unwrap();
        assert_eq!(parse_series(&text).unwrap(), records);
    }

    #[test]
    fn rejects_foreign_bytes() {
        assert!(parse_series("X").is_none());
        assert!(parse_series("VNRDabc").is_none());
        assert!(parse_series("EOP1").is_none());
    }

    #[test]
    fn rejects_a_line_indexed_asset() {
        let text = series_tsv::write_triples(&[(0.0, 3.0, 11999)]).unwrap();
        assert!(parse_series(&text).is_none());
    }

    #[test]
    fn names_the_three_quantities() {
        assert_eq!(component_name(COMP_INC), Some("venus_radar_inc_deg"));
        assert_eq!(component_name(COMP_OCP), Some("venus_radar_ocp"));
        assert_eq!(component_name(COMP_SCP), Some("venus_radar_scp"));
        assert_eq!(component_name(COMP_SCP + 1), None);
    }
}
