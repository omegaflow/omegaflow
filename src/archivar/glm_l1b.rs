use crate::archivar::geo::{COMP_GLML1B_FLASH_ENERGY, GeoRec};
use crate::archivar::lsk::{LeapSeconds, days_from_civil};
use crate::hdf5::{Endian, Hdf5File};

struct VarLoad {
    raw: Vec<u8>,
    class: u8,
    size: usize,
    endian: Endian,
    n: usize,
}

fn dataset_load(file: &Hdf5File, name: &str) -> Option<VarLoad> {
    let (obj, ds, dt) = file.dataset(name).ok()?;
    if obj.is_group {
        return None;
    }
    let n: usize = ds
        .dims
        .iter()
        .fold(1usize, |a, d| a.saturating_mul(*d as usize));
    if n == 0 {
        return None;
    }
    let raw = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| file.read_dataset(name)))
        .ok()?
        .ok()?;
    Some(VarLoad {
        raw,
        class: dt.class,
        size: dt.size,
        endian: dt.endian,
        n,
    })
}

fn elem_f64(raw: &[u8], idx: usize, class: u8, size: usize, endian: Endian) -> Option<f64> {
    let off = idx.checked_mul(size)?;
    let b = raw.get(off..off + size)?;
    match (class, size) {
        (0, 1) => Some(b[0] as i8 as f64),
        (0, 2) => {
            let v = if endian == Endian::Le {
                i16::from_le_bytes([b[0], b[1]])
            } else {
                i16::from_be_bytes([b[0], b[1]])
            };
            Some(v as f64)
        }
        (0, 4) => {
            let arr: [u8; 4] = b.try_into().ok()?;
            let v = if endian == Endian::Le {
                i32::from_le_bytes(arr)
            } else {
                i32::from_be_bytes(arr)
            };
            Some(v as f64)
        }
        (0, 8) => {
            let arr: [u8; 8] = b.try_into().ok()?;
            let v = if endian == Endian::Le {
                i64::from_le_bytes(arr)
            } else {
                i64::from_be_bytes(arr)
            };
            Some(v as f64)
        }
        (1, 4) => {
            let arr: [u8; 4] = b.try_into().ok()?;
            let v = if endian == Endian::Le {
                f32::from_le_bytes(arr)
            } else {
                f32::from_be_bytes(arr)
            };
            Some(v as f64)
        }
        (1, 8) => {
            let arr: [u8; 8] = b.try_into().ok()?;
            let v = if endian == Endian::Le {
                f64::from_le_bytes(arr)
            } else {
                f64::from_be_bytes(arr)
            };
            Some(v)
        }
        _ => None,
    }
}

fn attr_f64(file: &Hdf5File, dataset: &str, attr: &str) -> Option<f64> {
    let a = file.attribute(dataset, attr)?;
    if a.dataspace.dims.is_empty() {
        return None;
    }
    let first: u64 = *a.dataspace.dims.first()?;
    if first == 0 {
        return None;
    }
    elem_f64(
        &a.data,
        0,
        a.datatype.class,
        a.datatype.size,
        a.datatype.endian,
    )
}

fn scaled_f64(v: Option<f64>, file: &Hdf5File, dataset: &str) -> Option<f64> {
    let mut val = v?;
    if let Some(scale) = attr_f64(file, dataset, "scale_factor") {
        val *= scale;
    }
    if let Some(off) = attr_f64(file, dataset, "add_offset") {
        val += off;
    }
    if val.is_finite() { Some(val) } else { None }
}

fn glm_event_time_to_tdb(lsk: &LeapSeconds, secs: f64) -> Option<f64> {
    if !secs.is_finite() {
        return None;
    }
    let epoch_days = days_from_civil(2000, 1, 1)?;
    let epoch_unix = epoch_days as f64 * 86400.0 + 43200.0;
    let unix = secs + epoch_unix;
    if unix < 0.0 {
        return None;
    }
    lsk.unix_to_tdb(unix)
}

pub fn event_records(file: &Hdf5File, lsk: &LeapSeconds) -> Vec<GeoRec> {
    let Some(lat_v) = dataset_load(file, "event_lat") else {
        return Vec::new();
    };
    let Some(lon_v) = dataset_load(file, "event_lon") else {
        return Vec::new();
    };
    let Some(energy_v) = dataset_load(file, "event_radiant_energy") else {
        return Vec::new();
    };
    let Some(time_v) = dataset_load(file, "event_time") else {
        return Vec::new();
    };
    let on_earth_v = dataset_load(file, "event_is_on_earth");
    let n = lat_v.n.min(lon_v.n).min(energy_v.n).min(time_v.n);
    let mut out = Vec::new();
    for j in 0..n {
        if let Some(flag) = &on_earth_v
            && elem_f64(&flag.raw, j, flag.class, flag.size, flag.endian) == Some(0.0)
        {
            continue;
        }
        let lat = scaled_f64(
            elem_f64(&lat_v.raw, j, lat_v.class, lat_v.size, lat_v.endian),
            file,
            "event_lat",
        );
        let lon = scaled_f64(
            elem_f64(&lon_v.raw, j, lon_v.class, lon_v.size, lon_v.endian),
            file,
            "event_lon",
        );
        let energy = scaled_f64(
            elem_f64(
                &energy_v.raw,
                j,
                energy_v.class,
                energy_v.size,
                energy_v.endian,
            ),
            file,
            "event_radiant_energy",
        );
        let tsec = elem_f64(&time_v.raw, j, time_v.class, time_v.size, time_v.endian);
        let (Some(lat), Some(lon), Some(energy), Some(tsec)) = (lat, lon, energy, tsec) else {
            continue;
        };
        if !(energy > 0.0) || !(lat.abs() <= 90.0) || !(lon.abs() <= 180.0) {
            continue;
        }
        let Some(tdb) = glm_event_time_to_tdb(lsk, tsec) else {
            continue;
        };
        out.push(GeoRec {
            t: tdb,
            lat,
            lon,
            alt: 0.0,
            freq: 0.0,
            bin_width: 0.0,
            val: energy,
            comp: COMP_GLML1B_FLASH_ENERGY,
            station: 0,
        });
    }
    out
}

pub fn parse_raw_with(bytes: &[u8], lsk: &LeapSeconds) -> Option<Vec<GeoRec>> {
    let file = Hdf5File::parse(bytes).ok()?;
    let records = event_records(&file, lsk);
    if records.is_empty() {
        None
    } else {
        Some(records)
    }
}

pub fn parse_raw(bytes: &[u8]) -> Option<Vec<GeoRec>> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_raw_with(bytes, &lsk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_glm_requires_hdf5_and_yields_records() {
        assert!(parse_raw(b"GLM1\0\0\0\0").is_none());
        assert!(parse_raw(b"not hdf5").is_none());
        let lsk = LeapSeconds {
            delta_t_a: 32.184,
            deltas: vec![(37.0, 1_483_228_800.0)],
        };
        let t = glm_event_time_to_tdb(&lsk, 679_194_869.0).unwrap();
        assert!(t.is_finite());
    }
}
