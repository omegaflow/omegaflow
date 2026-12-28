use crate::archivar::json::{JsonVal, parse_json, scalar_of};
use crate::archivar::{Aperture, FieldConfig};
use crate::lsk::days_from_civil;

pub const COMP_E_E: u32 = 0;
pub const COMP_E_N: u32 = 1;

const COLUMNS: &[(u32, &str, &str, &str)] = &[
    (COMP_E_E, "usgs_geomag_e_e_mv_km", "mV/km", "E-E"),
    (COMP_E_N, "usgs_geomag_e_n_mv_km", "mV/km", "E-N"),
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

fn iso_to_unix(s: &str) -> Option<f64> {
    let (date, rest) = s.split_once('T')?;
    let (y, md) = date.split_once('-')?;
    let (m, d) = md.split_once('-')?;
    let days = days_from_civil(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?;
    let time = rest.strip_suffix('Z').unwrap_or(rest);
    let (hms, frac) = match time.split_once('.') {
        Some((a, b)) => (a, b.parse::<f64>().ok()?),
        None => (time, 0.0),
    };
    let mut parts = hms.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let mi: i64 = parts.next()?.parse().ok()?;
    let sec: i64 = parts.next()?.parse().ok()?;
    Some((days * 86_400 + h * 3600 + mi * 60 + sec) as f64 + frac)
}

fn element_index(name: &str) -> Option<u32> {
    match name {
        "E-E" => Some(COMP_E_E),
        "E-N" => Some(COMP_E_N),
        _ => None,
    }
}

pub fn parse_json_text(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let JsonVal::Obj(root) = parse_json(text)? else {
        return None;
    };
    let JsonVal::Arr(times_arr) = root.get("times")? else {
        return None;
    };
    let mut times = Vec::with_capacity(times_arr.len());
    for t in times_arr {
        let JsonVal::Str(s) = t else {
            return None;
        };
        times.push(iso_to_unix(s)?);
    }
    let JsonVal::Arr(values_arr) = root.get("values")? else {
        return None;
    };
    let mut series: Vec<(u32, Vec<Option<f64>>)> = Vec::new();
    for entry in values_arr {
        let JsonVal::Obj(o) = entry else {
            continue;
        };
        let element = o
            .get("metadata")
            .and_then(|m| match m {
                JsonVal::Obj(mm) => mm.get("element"),
                _ => None,
            })
            .and_then(|e| match e {
                JsonVal::Str(s) => Some(s.as_str()),
                _ => None,
            });
        let Some(name) = element else {
            continue;
        };
        let Some(idx) = element_index(name) else {
            continue;
        };
        let Some(JsonVal::Arr(vals)) = o.get("values") else {
            continue;
        };
        let col: Vec<Option<f64>> = vals.iter().map(scalar_of).collect();
        series.push((idx, col));
    }
    for (_, col) in &series {
        if col.len() != times.len() {
            return None;
        }
    }
    let mut out = Vec::new();
    for (element, vals) in series {
        for (i, t) in times.iter().enumerate() {
            if let Some(Some(v)) = vals.get(i)
                && v.is_finite()
            {
                out.push((*t, *v, element));
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    parse_json_text(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &str = r#"{"times":["2020-01-01T00:00:00.000Z","2020-01-01T00:00:01.000Z"],"values":[{"metadata":{"element":"E-E"},"values":[234.814,null]},{"metadata":{"element":"E-N"},"values":[-12.5,0.0]}]}"#;

    #[test]
    fn raw_json_keeps_present_components() {
        let records = parse_json_text(RAW).expect("raw JSON parses");
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].2, COMP_E_E);
        assert_eq!(records[0].1, 234.814);
        assert_eq!(records[2].2, COMP_E_N);
        assert_eq!(records[2].1, 0.0);
    }

    #[test]
    fn a_zero_is_a_real_measurement() {
        let text = r#"{"times":["2020-01-01T00:00:00Z"],"values":[{"metadata":{"element":"E-N"},"values":[0.0]}]}"#;
        assert_eq!(
            parse_json_text(text),
            Some(vec![(1_577_836_800.0, 0.0, COMP_E_N)])
        );
    }

    #[test]
    fn rejects_foreign_or_divergent_json() {
        assert!(parse_json_text("X").is_none());
        assert!(parse_json_text(r#"{"times":["2020-01-01T00:00:00Z"],"values":[{"metadata":{"element":"E-E"},"values":[1.0,2.0]}]}"#).is_none());
    }

    #[test]
    fn declared_fields_carry_the_read_site_names_and_units() {
        let fields = declared_fields(60.0);
        assert_eq!(fields.len(), COLUMNS.len());
        assert_eq!(fields[0].name, "usgs_geomag_e_e_mv_km");
        assert_eq!(fields[0].unit, "mV/km");
        assert_eq!(fields[1].name, "usgs_geomag_e_n_mv_km");
        assert_eq!(component_name(COMP_E_N), Some("usgs_geomag_e_n_mv_km"));
        assert_eq!(component_name(9), None);
    }
}
