use crate::archivar::FieldConfig;
use crate::archivar::series_tsv;

pub const UNIT: &str = "cps";

pub fn component_name(comp: u32) -> String {
    format!("mariner4_odg_dtype_{comp:02}")
}

pub fn declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    names
        .iter()
        .map(|name| {
            let name = name.clone();
            FieldConfig {
                key: name.clone(),
                name,
                band_id: None,
                tau,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: UNIT.to_string(),
                freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
                bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
                fold: None,
                aperture: crate::archivar::Aperture::None,
            }
        })
        .collect()
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    series_tsv::parse_triples(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_roundtrip_keeps_time_value_and_dtype() {
        let rows = vec![(1.0e9, 2114.0, 8u32), (1.0e9 + 60.0, -42.5, 8)];
        let text = series_tsv::write_triples(&rows).unwrap();
        assert_eq!(parse_series(&text), Some(rows));
    }

    #[test]
    fn parse_rejects_foreign_and_non_finite() {
        assert!(parse_series("").is_none());
        assert!(parse_series("XXXX").is_none());
        assert!(series_tsv::write_triples(&[(1.0, f64::NAN, 8)]).is_none());
    }

    #[test]
    fn declared_fields_carry_dtype_names_em_and_no_band() {
        let names: Vec<String> = (1..=3).map(component_name).collect();
        let fields = declared_fields(&names, 60.0);
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[0].name, "mariner4_odg_dtype_01");
        assert_eq!(fields[0].unit, UNIT);
        assert_eq!(fields[0].freq, crate::archivar::spectral::SPECTRAL_NO_BAND);
    }

    #[test]
    fn reference_tsv_has_25_rows() {
        const REF: &str = include_str!("mariner_fixtures/mariner4_odg_first.tsv");
        let expected: Vec<(f64, f64, u32)> = REF
            .lines()
            .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
            .map(|line| {
                let cells: Vec<&str> = line.split('\t').collect();
                assert_eq!(cells.len(), 3);
                (
                    cells[0].parse().expect("f64 time"),
                    cells[1].parse().expect("f64 value"),
                    cells[2].parse().expect("u32 dtype"),
                )
            })
            .collect();
        assert_eq!(expected.len(), 25);
    }
}
