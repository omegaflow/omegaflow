use crate::archivar::text_table;
use crate::archivar::FieldConfig;

pub const UNIT: &str = "relative";

pub fn component_name(comp: u32) -> String {
    format!("mariner_m10_edr_col_{comp:04}")
}

pub fn declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    names
        .iter()
        .enumerate()
        .map(|(comp, _)| {
            let name = component_name(comp as u32);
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

pub fn write_tsv(images: &[(f64, Vec<u16>)]) -> Option<String> {
    let pixels = images.first()?.1.len();
    let mut rows = Vec::new();
    for (epoch, values) in images {
        if values.len() != pixels || !epoch.is_finite() {
            return None;
        }
        for (j, v) in values.iter().enumerate() {
            rows.push((*epoch, f64::from(*v), j as u32));
        }
    }
    text_table::write_series(&rows)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    text_table::parse_series(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_roundtrip_flattens_each_image_to_column_rows() {
        let images = vec![
            (1.5e8, vec![10u16, 20, 30]),
            (1.5e8 + 1.0, vec![40u16, 50, 60]),
        ];
        let text = write_tsv(&images).expect("tsv writes");
        let series = parse_tsv(text.as_bytes()).expect("series parses");
        assert_eq!(
            series,
            vec![
                (1.5e8, 10.0, 0),
                (1.5e8, 20.0, 1),
                (1.5e8, 30.0, 2),
                (1.5e8 + 1.0, 40.0, 0),
                (1.5e8 + 1.0, 50.0, 1),
                (1.5e8 + 1.0, 60.0, 2),
            ]
        );
    }

    #[test]
    fn parse_rejects_foreign_truncated_and_non_finite() {
        assert!(parse_tsv(b"").is_none());
        assert!(parse_tsv(b"XXXX").is_none());
        let text = write_tsv(&[(1.0, vec![1u16, 2])]).unwrap();
        assert!(parse_tsv(format!("{text}extra\n").as_bytes()).is_none());
        assert!(write_tsv(&[(f64::NAN, vec![1u16, 2])]).is_none());
    }

    #[test]
    fn declared_fields_carry_column_names_em_relative_and_no_band() {
        let names: Vec<String> = (0..2).map(component_name).collect();
        let fields = declared_fields(&names, 60.0);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].name, "mariner_m10_edr_col_0000");
        assert_eq!(fields[1].name, "mariner_m10_edr_col_0001");
        assert_eq!(fields[0].unit, UNIT);
        assert_eq!(fields[0].tau, 60.0);
        assert_eq!(fields[0].freq, crate::archivar::spectral::SPECTRAL_NO_BAND);
        assert_eq!(
            fields[0].bin_width,
            crate::archivar::spectral::SPECTRAL_NO_BAND
        );
        assert_eq!(fields[0].aperture, crate::archivar::Aperture::None);
    }
}
