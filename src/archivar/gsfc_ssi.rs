use crate::archivar::series_tsv;

pub const COMP_COUNT: u32 = 3;

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let rows = series_tsv::parse_triples(text)?;
    if rows.iter().any(|(_, _, comp)| *comp >= COMP_COUNT) {
        return None;
    }
    Some(rows)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        0 => Some("gsfc_ssi_irradiance_slot_0"),
        1 => Some("gsfc_ssi_irradiance_slot_1"),
        2 => Some("gsfc_ssi_irradiance_slot_2"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_keeps_three_irradiance_slots() {
        let records = vec![(100.0, 0.2055, 0), (100.0, 0.1134, 1), (100.0, 0.1101, 2)];
        let text = series_tsv::write_triples(&records).unwrap();
        assert_eq!(parse_series(&text), Some(records));
        assert_eq!(component_name(2), Some("gsfc_ssi_irradiance_slot_2"));
        assert!(component_name(3).is_none());
    }

    #[test]
    fn foreign_and_out_of_range_slots_stay_unread() {
        assert!(parse_series("XXXX").is_none());
        let text = series_tsv::write_triples(&[(100.0, 0.2, 3)]).unwrap();
        assert!(parse_series(&text).is_none());
        assert!(series_tsv::write_triples(&[(f64::NAN, 0.2, 0)]).is_none());
    }
}
