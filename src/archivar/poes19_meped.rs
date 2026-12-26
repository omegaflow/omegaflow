use crate::archivar::cdf::{CdfFile, value_present};
use crate::archivar::{Aperture, FieldConfig};
use std::collections::HashMap;

pub const COMP_ELE_FLUX: u32 = 0;
pub const COMP_PRO_P6_FLUX: u32 = 1;

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_ELE_FLUX, "poes19_meped_ele_flux", "pfu"),
    (COMP_PRO_P6_FLUX, "poes19_meped_pro_p6_flux", "pfu"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Poes19MepedRecord {
    pub t_unix: f64,
    pub ele_flux: f64,
    pub pro_p6_flux: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OrbitSample {
    pub t: f64,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: f64,
}

impl Poes19MepedRecord {
    fn values(&self) -> [(u32, f64); 2] {
        [
            (COMP_ELE_FLUX, self.ele_flux),
            (COMP_PRO_P6_FLUX, self.pro_p6_flux),
        ]
    }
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

pub fn parse_cdf(bytes: &[u8]) -> Option<Vec<Poes19MepedRecord>> {
    let file = CdfFile::parse(bytes).ok()?;
    let epoch_var = file.var("Epoch")?;
    let epoch = file.epoch_map(bytes, epoch_var).ok()?;
    let ele = scalar_map(&file, bytes, "mep_ele_flux")?;
    let pro = scalar_map(&file, bytes, "mep_pro_flux_p6")?;
    let mut out = Vec::with_capacity(epoch.len());
    for (rec, t) in &epoch {
        let (Some(&e), Some(&p)) = (ele.get(rec), pro.get(rec)) else {
            continue;
        };
        if !value_present(*t) || !value_present(e) || !value_present(p) {
            continue;
        }
        out.push(Poes19MepedRecord {
            t_unix: *t,
            ele_flux: e,
            pro_p6_flux: p,
        });
    }
    out.sort_by(|a, b| a.t_unix.total_cmp(&b.t_unix));
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_orbit(bytes: &[u8]) -> Option<Vec<OrbitSample>> {
    let file = CdfFile::parse(bytes).ok()?;
    let epoch_var = file.var("Epoch")?;
    let epoch = file.epoch_map(bytes, epoch_var).ok()?;
    let lat = scalar_map(&file, bytes, "lat")?;
    let lon = scalar_map(&file, bytes, "lon")?;
    let alt = scalar_map(&file, bytes, "alt")?;
    let mut out = Vec::new();
    for (rec, t) in &epoch {
        let (Some(&la), Some(&lo), Some(&al)) = (lat.get(rec), lon.get(rec), alt.get(rec)) else {
            continue;
        };
        if !value_present(*t) || !value_present(la) || !value_present(lo) || !value_present(al) {
            continue;
        }
        out.push(OrbitSample {
            t: *t,
            lat_deg: la,
            lon_deg: lo,
            alt_m: al * 1000.0,
        });
    }
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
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
    let records = parse_cdf(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len() * 2);
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        for (comp, v) in r.values() {
            out.push((t, v, comp));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_cdf_is_void() {
        assert!(parse_cdf(b"XXXX").is_none());
        assert!(parse_cdf(b"CDF").is_none());
        assert!(parse_orbit(b"XXXX").is_none());
    }

    #[test]
    fn absent_value_is_not_a_record() {
        assert!(!value_present(f64::NAN));
        assert!(!value_present(f64::INFINITY));
        assert!(value_present(0.0));
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_ELE_FLUX), Some("poes19_meped_ele_flux"));
        assert_eq!(
            component_name(COMP_PRO_P6_FLUX),
            Some("poes19_meped_pro_p6_flux")
        );
        assert_eq!(component_name(2), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].name, "poes19_meped_ele_flux");
        assert_eq!(fields[1].unit, "pfu");
    }
}
