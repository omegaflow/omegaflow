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
        0 => Some("sim_240nm_irradiance"),
        1 => Some("sim_300nm_irradiance"),
        2 => Some("sim_380nm_irradiance"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_names_the_three_sim_windows() {
        let records = vec![(200.0, 0.041, 0), (200.0, 0.500, 1), (200.0, 0.600, 2)];
        let text = series_tsv::write_triples(&records).unwrap();
        assert_eq!(parse_series(&text), Some(records));
        assert_eq!(component_name(0), Some("sim_240nm_irradiance"));
        assert_eq!(component_name(2), Some("sim_380nm_irradiance"));
    }

    #[test]
    fn foreign_and_out_of_range_slots_stay_unread() {
        let text = series_tsv::write_triples(&[(200.0, 0.5, 1)]).unwrap();
        assert!(parse_series("XXXX").is_none());
        assert!(parse_series(&text[..text.len() - 1]).is_some());
        assert!(parse_series(&series_tsv::write_triples(&[(200.0, 0.5, 3)]).unwrap()).is_none());
        assert!(series_tsv::write_triples(&[(200.0, f64::INFINITY, 1)]).is_none());
    }
}
