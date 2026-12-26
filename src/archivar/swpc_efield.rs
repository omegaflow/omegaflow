use crate::archivar::json::{JsonVal, jnum, jpath_val, parse_json};
use crate::archivar::text_table;
use crate::archivar::{Aperture, FieldConfig};

pub const COMP_EX: u32 = 0;
pub const COMP_EY: u32 = 1;

const COLUMNS: &[(u32, &str, &str, &str)] = &[
    (COMP_EX, "swpc_efield_ex", "v/m", "Ex"),
    (COMP_EY, "swpc_efield_ey", "v/m", "Ey"),
];

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    COLUMNS
        .iter()
        .map(|(_, name, unit, _)| FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: (*unit).to_string(),
            freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: Aperture::None,
        })
        .collect()
}

fn mean_of(features: &[JsonVal], key: &str) -> Option<f64> {
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for feature in features {
        let Some(props) = jpath_val(feature, "properties") else {
            continue;
        };
        let Some(v) = jnum(props, key) else {
            continue;
        };
        if !v.is_finite() {
            continue;
        }
        sum += v;
        n += 1;
    }
    if n == 0 { None } else { Some(sum / n as f64) }
}

pub fn parse_frame(bytes: &[u8]) -> Option<(Option<f64>, Option<f64>)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let json = parse_json(text)?;
    let JsonVal::Arr(features) = jpath_val(&json, "features")? else {
        return None;
    };
    let ex = mean_of(features, "Ex").map(|v| v * 1e-6);
    let ey = mean_of(features, "Ey").map(|v| v * 1e-6);
    if ex.is_none() && ey.is_none() {
        None
    } else {
        Some((ex, ey))
    }
}

pub fn write_tsv(rows: &[(f64, f64, u32)]) -> Option<String> {
    if rows.iter().any(|&(_, _, c)| c > COMP_EY) {
        return None;
    }
    text_table::write_series(rows)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rows = text_table::parse_series(text)?;
    if rows.iter().any(|&(_, _, c)| c > COMP_EY) {
        return None;
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = concat!(
        r#"{"time_tag": "2026-10-08", "cadence": 60, "product_version": "US-Canada-1D", "#,
        r#""type": "FeatureCollection", "features": ["#,
        r#"{"type": "Feature", "geometry": {"type": "Point", "coordinates": [-139.0, 60.0]}, "#,
        r#""properties": {"Ex": 1.0, "Ey": -2.0, "quality_flag": 5}}, "#,
        r#"{"type": "Feature", "geometry": {"type": "Point", "coordinates": [-138.0, 61.0]}, "#,
        r#""properties": {"Ex": 3.0, "Ey": null, "quality_flag": 4}}, "#,
        r#"{"type": "Feature", "geometry": {"type": "Point", "coordinates": [-137.0, 62.0]}, "#,
        r#""properties": {"Ex": null, "Ey": -4.0, "quality_flag": 3}}]}"#,
    );

    #[test]
    fn a_frame_carries_the_signed_continental_grid_mean_of_ex_and_ey() {
        let (ex, ey) = parse_frame(FIXTURE.as_bytes()).expect("the frame parses");
        assert_eq!(ex, Some(2.0 * 1e-6));
        assert_eq!(ey, Some(-3.0 * 1e-6));
    }

    #[test]
    fn a_null_or_missing_component_stays_absent_from_the_mean() {
        let body = concat!(
            r#"{"features": ["#,
            r#"{"properties": {"Ex": 5.0, "Ey": null}},"#,
            r#"{"properties": {"Ex": null, "Ey": -1.0}}, "#,
            r#"{"properties": {"Ex": 7.0}}]}"#,
        );
        let (ex, ey) = parse_frame(body.as_bytes()).unwrap();
        assert_eq!(ex, Some(6.0 * 1e-6));
        assert_eq!(ey, Some(-1e-6));
    }

    #[test]
    fn a_frame_without_a_measurable_component_is_void() {
        assert!(parse_frame(b"").is_none());
        assert!(parse_frame(b"not json").is_none());
        assert!(parse_frame(br#"{"time_tag": "2026-10-08"}"#).is_none());
        assert!(parse_frame(br#"{"features": []}"#).is_none());
        assert!(
            parse_frame(br#"{"features": [{"properties": {"Ex": null, "Ey": null}}]}"#).is_none()
        );
    }

    #[test]
    fn a_zero_is_a_real_measurement() {
        let (ex, ey) = parse_frame(br#"{"features": [{"properties": {"Ex": 0.0, "Ey": 0.0}}]}"#)
            .expect("a zero field is measured");
        assert_eq!(ex, Some(0.0));
        assert_eq!(ey, Some(0.0));
    }

    #[test]
    fn roundtrip_keeps_present_and_absent_components() {
        let rows = vec![
            (100.0, 1.5, COMP_EX),
            (100.0, -2.0, COMP_EY),
            (200.0, 0.5, COMP_EX),
        ];
        let text = write_tsv(&rows).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(rows));
    }

    #[test]
    fn an_absent_component_stays_absent_through_the_roundtrip() {
        let text = write_tsv(&[(100.0, 1.5, COMP_EX)]).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed, vec![(100.0, 1.5, COMP_EX)]);
    }

    #[test]
    fn a_truncated_or_foreign_asset_is_void() {
        assert!(parse_tsv(b"XXXX").is_none());
        assert!(parse_tsv(b"tdb_s\tvalue\tcomp\n100\t1.5\n").is_none());
    }

    #[test]
    fn declared_fields_carry_the_read_site_names_and_units() {
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), COLUMNS.len());
        assert_eq!(fields[0].name, "swpc_efield_ex");
        assert_eq!(fields[0].unit, "v/m");
        assert_eq!(fields[1].name, "swpc_efield_ey");
        assert_eq!(component_name(COMP_EY), Some("swpc_efield_ey"));
        assert_eq!(component_name(9), None);
    }
}
