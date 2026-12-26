use crate::archivar::series_tsv;

pub const COMP_171: u32 = 0;
pub const COMP_195: u32 = 1;
pub const COMP_284: u32 = 2;
pub const COMP_304: u32 = 3;

pub fn wavelength(comp: u32) -> Option<u32> {
    match comp {
        COMP_171 => Some(171),
        COMP_195 => Some(195),
        COMP_284 => Some(284),
        COMP_304 => Some(304),
        _ => None,
    }
}

pub fn comp_of_wavelength(wavelnth: u32) -> Option<u32> {
    match wavelnth {
        171 => Some(COMP_171),
        195 => Some(COMP_195),
        284 => Some(COMP_284),
        304 => Some(COMP_304),
        _ => None,
    }
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_171 => Some("stereo_euvi_171_mean"),
        COMP_195 => Some("stereo_euvi_195_mean"),
        COMP_284 => Some("stereo_euvi_284_mean"),
        COMP_304 => Some("stereo_euvi_304_mean"),
        _ => None,
    }
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let rows = series_tsv::parse_triples(text)?;
    if rows.iter().any(|(_, _, comp)| wavelength(*comp).is_none()) {
        return None;
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![(10.0, 1200.5, COMP_195), (20.0, 900.0, COMP_171)];
        let text = series_tsv::write_triples(&records).unwrap();
        assert_eq!(parse_series(&text).unwrap(), records);
    }

    #[test]
    fn rejects_foreign_bytes() {
        assert!(parse_series("").is_none());
        assert!(parse_series("XXXX").is_none());
    }

    #[test]
    fn rejects_unknown_band() {
        let text = series_tsv::write_triples(&[(10.0, 1.0, 4)]).unwrap();
        assert!(parse_series(&text).is_none());
    }

    #[test]
    fn wavelength_and_component_names_are_bijective() {
        for comp in [COMP_171, COMP_195, COMP_284, COMP_304] {
            let w = wavelength(comp).unwrap();
            assert_eq!(comp_of_wavelength(w), Some(comp));
            assert!(component_name(comp).unwrap().starts_with("stereo_euvi_"));
        }
        assert_eq!(comp_of_wavelength(193), None);
        assert_eq!(component_name(7), None);
    }
}
