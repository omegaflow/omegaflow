use crate::archivar::{Aperture, FieldConfig};
use crate::cdf::{CdfFile, value_present};
use std::collections::HashMap;

pub const COMP_FAC: u32 = 0;

const COLUMNS: &[(u32, &str, &str)] = &[(COMP_FAC, "field_aligned_current_density", "uA/m2")];

#[derive(Clone, Debug, PartialEq)]
pub struct SwarmFacRecord {
    pub t_unix: f64,
    pub lat: f64,
    pub lon: f64,
    pub r_km: f64,
    pub fac_uam2: f64,
}

fn scalar_map(file: &CdfFile, bytes: &[u8], name: &str) -> Option<HashMap<u32, f64>> {
    let var = file.var(name)?;
    let records = file.var_records(bytes, var).ok()?;
    let mut map = HashMap::with_capacity(records.len());
    for (rec, vals) in records {
        if let Some(v) = vals.first().copied() {
            map.insert(rec, v);
        }
    }
    Some(map)
}

pub fn parse_records(bytes: &[u8]) -> Option<Vec<SwarmFacRecord>> {
    let file = CdfFile::parse(bytes).ok()?;
    let epoch_var = file.var("Timestamp")?;
    let epoch = file.epoch_map(bytes, epoch_var).ok()?;
    let lat = scalar_map(&file, bytes, "Latitude")?;
    let lon = scalar_map(&file, bytes, "Longitude")?;
    let radius = scalar_map(&file, bytes, "Radius")?;
    let fac = scalar_map(&file, bytes, "FAC")?;
    let mut out = Vec::with_capacity(epoch.len());
    for (rec, t) in &epoch {
        let (Some(&la), Some(&lo), Some(&ra), Some(&fa)) =
            (lat.get(rec), lon.get(rec), radius.get(rec), fac.get(rec))
        else {
            continue;
        };
        let radius_km = ra / 1000.0;
        let all_present = value_present(*t)
            && value_present(la)
            && value_present(lo)
            && value_present(radius_km)
            && value_present(fa);
        if !all_present || radius_km <= 0.0 {
            continue;
        }
        out.push(SwarmFacRecord {
            t_unix: *t,
            lat: la,
            lon: lo,
            r_km: radius_km,
            fac_uam2: fa,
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

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_records(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        out.push((t, r.fac_uam2, COMP_FAC));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_bytes_are_void() {
        assert!(parse_series(b"XXXX").is_none());
        assert!(parse_series(b"SWFC").is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(
            component_name(COMP_FAC),
            Some("field_aligned_current_density")
        );
        assert_eq!(component_name(1), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "field_aligned_current_density");
        assert_eq!(fields[0].unit, "uA/m2");
    }
}
