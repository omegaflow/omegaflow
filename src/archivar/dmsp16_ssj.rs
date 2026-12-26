use crate::archivar::cdf::{CdfFile, value_present};
use crate::archivar::{Aperture, FieldConfig};
use std::collections::HashMap;

pub const COMP_ELE: u32 = 0;
pub const COMP_ION: u32 = 1;

const SATS: [&str; 3] = ["dmsp16_ssj", "dmsp17_ssj", "dmsp18_ssj"];
const NAMES: [[&str; 2]; 3] = [
    ["electron_energy_flux", "ion_energy_flux"],
    ["electron_energy_flux", "ion_energy_flux"],
    ["electron_energy_flux", "ion_energy_flux"],
];
const UNIT: &str = "eV/cm2/ster/s";

fn sat_index(format: &str) -> Option<usize> {
    SATS.iter().position(|s| *s == format)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dmsp16SsjRecord {
    pub lat: f64,
    pub lon: f64,
    pub r_km: f64,
    pub t_unix: f64,
    pub ele_flux: f64,
    pub ion_flux: f64,
}

impl Dmsp16SsjRecord {
    fn values(&self) -> [(u32, f64); 2] {
        [(COMP_ELE, self.ele_flux), (COMP_ION, self.ion_flux)]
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

pub fn parse_cdf(bytes: &[u8]) -> Option<Vec<Dmsp16SsjRecord>> {
    let file = CdfFile::parse(bytes).ok()?;
    let epoch_var = file.var("Epoch")?;
    let epoch = file.epoch_map(bytes, epoch_var).ok()?;
    let lat = scalar_map(&file, bytes, "SC_GEOCENTRIC_LAT")?;
    let lon = scalar_map(&file, bytes, "SC_GEOCENTRIC_LON")?;
    let radius = scalar_map(&file, bytes, "SC_GEOCENTRIC_R")?;
    let ele = scalar_map(&file, bytes, "ELE_TOTAL_ENERGY_FLUX")?;
    let ion = scalar_map(&file, bytes, "ION_TOTAL_ENERGY_FLUX")?;
    let mut out = Vec::with_capacity(epoch.len());
    for (rec, t) in &epoch {
        let (Some(&la), Some(&lo), Some(&r), Some(&e), Some(&i)) = (
            lat.get(rec),
            lon.get(rec),
            radius.get(rec),
            ele.get(rec),
            ion.get(rec),
        ) else {
            continue;
        };
        if !value_present(*t)
            || !value_present(la)
            || !value_present(lo)
            || !value_present(r)
            || !value_present(e)
            || !value_present(i)
            || r <= 0.0
        {
            continue;
        }
        out.push(Dmsp16SsjRecord {
            lat: la,
            lon: lo,
            r_km: r,
            t_unix: *t,
            ele_flux: e,
            ion_flux: i,
        });
    }
    out.sort_by(|a, b| {
        a.t_unix
            .total_cmp(&b.t_unix)
            .then(a.lat.total_cmp(&b.lat))
            .then(a.lon.total_cmp(&b.lon))
    });
    if out.is_empty() { None } else { Some(out) }
}

pub fn component_name_for(format: &str, comp: u32) -> Option<&'static str> {
    let i = sat_index(format)?;
    NAMES[i].get(comp as usize).copied()
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    component_name_for("dmsp16_ssj", comp)
}

pub fn declared_fields_for(format: &str, tau: f64) -> Vec<FieldConfig> {
    let Some(i) = sat_index(format) else {
        return Vec::new();
    };
    NAMES[i]
        .iter()
        .map(|name| FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: UNIT.to_string(),
            freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: Aperture::None,
        })
        .collect()
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    declared_fields_for("dmsp16_ssj", tau)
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
        assert!(!value_present(f64::NAN));
        assert!(value_present(0.0));
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_ELE), Some("electron_energy_flux"));
        assert_eq!(component_name(COMP_ION), Some("ion_energy_flux"));
        assert_eq!(component_name(2), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].unit, "eV/cm2/ster/s");
        assert_eq!(fields[1].name, "ion_energy_flux");
    }
}
