use crate::archivar::{Aperture, FieldConfig};

pub const COMP_TEC: u32 = 0;

const COLUMNS: &[(u32, &str, &str)] = &[(COMP_TEC, "cdaweb_tec_tecu", "TECU")];
const HEADER: &str = "lat_deg\tlon_deg\ttec_tecu\tt_unix";

#[derive(Clone, Debug, PartialEq)]
pub struct CdawebTecRecord {
    pub t_unix: f64,
    pub lat: f64,
    pub lon: f64,
    pub tec_tecu: f64,
}

pub fn write_tsv(records: &[CdawebTecRecord]) -> Option<String> {
    if records.is_empty() {
        return None;
    }
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in records {
        if !r.t_unix.is_finite()
            || !r.lat.is_finite()
            || !r.lon.is_finite()
            || !r.tec_tecu.is_finite()
        {
            return None;
        }
        out.push_str(&format!(
            "{:.17e}\t{:.17e}\t{:.17e}\t{:.17e}\n",
            r.lat, r.lon, r.tec_tecu, r.t_unix
        ));
    }
    Some(out)
}

pub fn parse_tsv(text: &str) -> Option<Vec<CdawebTecRecord>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == HEADER {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != 4 {
            return None;
        }
        let lat = cells[0].trim().parse::<f64>().ok()?;
        let lon = cells[1].trim().parse::<f64>().ok()?;
        let tec_tecu = cells[2].trim().parse::<f64>().ok()?;
        let t_unix = cells[3].trim().parse::<f64>().ok()?;
        if !lat.is_finite() || !lon.is_finite() || !tec_tecu.is_finite() || !t_unix.is_finite() {
            return None;
        }
        out.push(CdawebTecRecord {
            t_unix,
            lat,
            lon,
            tec_tecu,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    COLUMNS
        .iter()
        .map(|(_, name, unit)| FieldConfig {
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

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_tsv(text)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        out.push((t, r.tec_tecu, COMP_TEC));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_roundtrip_holds_for_the_compiler_layout() {
        let records = [
            CdawebTecRecord {
                lat: 87.5,
                lon: -180.0,
                tec_tecu: 3.9,
                t_unix: 1_602_633_600.0,
            },
            CdawebTecRecord {
                lat: 85.0,
                lon: -175.0,
                tec_tecu: 0.0,
                t_unix: 1_602_634_500.0,
            },
        ];
        let text = write_tsv(&records).expect("tsv writes");
        assert_eq!(parse_tsv(&text).as_deref(), Some(records.as_slice()));
        let series = parse_series(&text).expect("series parses");
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].2, COMP_TEC);
    }

    #[test]
    fn foreign_text_is_void() {
        assert!(parse_tsv("XXXX").is_none());
        assert!(parse_tsv("CTEC").is_none());
    }

    #[test]
    fn an_absent_value_is_never_a_fabricated_zero() {
        assert!(
            write_tsv(&[CdawebTecRecord {
                lat: f64::NAN,
                lon: 1.0,
                tec_tecu: 1.0,
                t_unix: 100.0,
            }])
            .is_none()
        );
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_TEC), Some("cdaweb_tec_tecu"));
        assert_eq!(component_name(1), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "cdaweb_tec_tecu");
        assert_eq!(fields[0].unit, "TECU");
    }
}
