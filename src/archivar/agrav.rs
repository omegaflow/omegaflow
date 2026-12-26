use crate::archivar::FieldConfig;
use crate::archivar::series_tsv;

pub const COMP_GRAVITY: u32 = 0;

const COLUMNS: &[(u32, &str, &str)] = &[(COMP_GRAVITY, "agrav_gravity_ms2", "m/s2")];

#[derive(Clone, Debug, PartialEq)]
pub struct AgravRecord {
    pub epoch_tdb: f64,
    pub gravity: f64,
}

pub fn plausible_gravity(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

pub fn to_rows(records: &[AgravRecord]) -> Option<Vec<(f64, f64, u32)>> {
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        if !r.epoch_tdb.is_finite() || !plausible_gravity(r.gravity) {
            return None;
        }
        out.push((r.epoch_tdb, r.gravity, COMP_GRAVITY));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn write_tsv(records: &[AgravRecord]) -> Option<String> {
    let rows = to_rows(records)?;
    series_tsv::write_triples(&rows)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    let mut out = Vec::with_capacity(COLUMNS.len());
    for (comp, name, unit) in COLUMNS {
        if component_name(*comp).is_none() {
            continue;
        }
        out.push(FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: (*unit).to_string(),
            freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: crate::archivar::Aperture::None,
        });
    }
    out
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let rows = series_tsv::parse_triples(text)?;
    if rows
        .iter()
        .any(|(t, v, comp)| !t.is_finite() || !plausible_gravity(*v) || *comp != COMP_GRAVITY)
    {
        return None;
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(epoch_tdb: f64, gravity: f64) -> AgravRecord {
        AgravRecord { epoch_tdb, gravity }
    }

    #[test]
    fn tsv_keeps_the_epoch_and_the_gravity() {
        let records = vec![record(0.0, 9.7803359), record(123456789.0, 9.794341)];
        let text = write_tsv(&records).expect("finite records encode");
        let parsed = parse_series(&text).expect("series parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], (0.0, 9.7803359, COMP_GRAVITY));
        assert_eq!(parsed[1], (123456789.0, 9.794341, COMP_GRAVITY));
    }

    #[test]
    fn an_implausible_gravity_is_refused_at_the_write_site() {
        assert!(write_tsv(&[record(0.0, 0.0)]).is_none());
        assert!(write_tsv(&[record(0.0, -1.0)]).is_none());
        assert!(write_tsv(&[record(0.0, f64::NAN)]).is_none());
        assert!(write_tsv(&[record(f64::NAN, 9.78)]).is_none());
    }

    #[test]
    fn a_truncated_or_foreign_text_is_void() {
        assert!(parse_series("XXXX").is_none());
        let text = write_tsv(&[record(0.0, 9.78)]).expect("finite record encodes");
        assert!(parse_series(&text[..text.len() - 1]).is_some());
    }

    #[test]
    fn declared_fields_carry_the_read_site_name_and_unit() {
        let fields = declared_fields(604800.0);
        assert_eq!(fields.len(), COLUMNS.len());
        assert_eq!(fields[0].name, "agrav_gravity_ms2");
        assert_eq!(fields[0].unit, "m/s2");
        assert_eq!(component_name(COMP_GRAVITY), Some("agrav_gravity_ms2"));
        assert_eq!(component_name(9), None);
    }
}
