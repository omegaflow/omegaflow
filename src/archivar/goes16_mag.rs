use crate::archivar::hdf5::Hdf5File;
use crate::archivar::{Aperture, FieldConfig};

const J2K_UNIX: f64 = 946728000.0;
const FILL: f64 = -9999.0;

pub const COMP_BX: u32 = 0;
pub const COMP_BY: u32 = 1;
pub const COMP_BZ: u32 = 2;

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_BX, "goes16_mag_bx_nt", "nT"),
    (COMP_BY, "goes16_mag_by_nt", "nT"),
    (COMP_BZ, "goes16_mag_bz_nt", "nT"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct OrbitSample {
    pub t_tdb: f64,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub radius_m: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Goes16MagRecord {
    pub t_tdb: f64,
    pub bx_nt: f64,
    pub by_nt: f64,
    pub bz_nt: f64,
}

impl Goes16MagRecord {
    fn values(&self) -> [(u32, f64); 3] {
        [
            (COMP_BX, self.bx_nt),
            (COMP_BY, self.by_nt),
            (COMP_BZ, self.bz_nt),
        ]
    }
}

fn component(b: &[f64], row: usize, comp: usize, fill: f64) -> Option<f64> {
    let v = *b.get(row * 3 + comp)?;
    if v.is_finite() && v != fill {
        Some(v)
    } else {
        None
    }
}

pub fn parse_netcdf(bytes: &[u8], dataset: &str) -> Option<Vec<Goes16MagRecord>> {
    let file = Hdf5File::parse(bytes).ok()?;
    let time = file.read_f64_dataset("time").ok()?;
    let field = file.read_f64_dataset(dataset).ok()?;
    let t_fill = match file.attr_f64("time", "_FillValue") {
        Some(v) => v,
        None => FILL,
    };
    let b_fill = match file.attr_f64(dataset, "_FillValue") {
        Some(v) => v,
        None => FILL,
    };
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(time.len());
    for (i, t) in time.iter().enumerate() {
        if !t.is_finite() || *t == t_fill {
            continue;
        }
        let (Some(bx), Some(by), Some(bz)) = (
            component(&field, i, 0, b_fill),
            component(&field, i, 1, b_fill),
            component(&field, i, 2, b_fill),
        ) else {
            continue;
        };
        let Some(tdb) = lsk.unix_to_tdb(*t + J2K_UNIX) else {
            continue;
        };
        out.push(Goes16MagRecord {
            t_tdb: tdb,
            bx_nt: bx,
            by_nt: by,
            bz_nt: bz,
        });
    }
    out.sort_by(|a, b| a.t_tdb.total_cmp(&b.t_tdb));
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_orbit(bytes: &[u8]) -> Option<Vec<OrbitSample>> {
    let file = Hdf5File::parse(bytes).ok()?;
    let llr = file.read_f64_dataset("orbit_llr_geo").ok()?;
    let orbit_time = file.read_f64_dataset("time_orbit").ok()?;
    if orbit_time.is_empty() || llr.len() < orbit_time.len() * 3 {
        return None;
    }
    let fill = match file.attr_f64("orbit_llr_geo", "_FillValue") {
        Some(v) => v,
        None => FILL,
    };
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(orbit_time.len());
    for (i, t) in orbit_time.iter().enumerate() {
        let lat = llr[i * 3];
        let lon = llr[i * 3 + 1];
        let radius = llr[i * 3 + 2];
        if ![*t, lat, lon, radius]
            .iter()
            .all(|v| v.is_finite() && *v != fill)
        {
            continue;
        }
        let Some(tdb) = lsk.unix_to_tdb(*t + J2K_UNIX) else {
            continue;
        };
        out.push(OrbitSample {
            t_tdb: tdb,
            lat_deg: lat,
            lon_deg: lon,
            radius_m: radius,
        });
    }
    out.sort_by(|a, b| a.t_tdb.total_cmp(&b.t_tdb));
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
    let records = parse_netcdf(bytes, "b_gsm")?;
    let mut out = Vec::with_capacity(records.len() * 3);
    for r in records {
        for (comp, v) in r.values() {
            out.push((r.t_tdb, v, comp));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_BX), Some("goes16_mag_bx_nt"));
        assert_eq!(component_name(COMP_BY), Some("goes16_mag_by_nt"));
        assert_eq!(component_name(COMP_BZ), Some("goes16_mag_bz_nt"));
        assert_eq!(component_name(3), None);
        let fields = declared_fields(60.0);
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[0].unit, "nT");
        assert_eq!(fields[2].name, "goes16_mag_bz_nt");
    }

    #[test]
    fn foreign_netcdf_is_void() {
        assert!(parse_netcdf(b"XXXX", "b_gsm").is_none());
        assert!(parse_orbit(b"XXXX").is_none());
    }

    #[test]
    fn component_filter_drops_fill_and_nonfinite() {
        let b = vec![1.0, 2.0, 3.0, FILL, 5.0, 6.0];
        assert_eq!(component(&b, 0, 0, FILL), Some(1.0));
        assert_eq!(component(&b, 1, 0, FILL), None);
    }
}
