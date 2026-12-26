use crate::archivar::embedded_lsk;
use crate::archivar::geo::GeoRec;
use crate::archivar::hdf5::{Endian, Hdf5Attribute, Hdf5File, Hdf5Note};
use crate::archivar::inflate::zip_members;
use crate::archivar::units::cf_time_unix_seconds;
use crate::lsk::days_from_civil;

const SECS_PER_DAY: f64 = 86400.0;
const COMP_SO2: u32 = 1;

fn attr_text(a: &Hdf5Attribute) -> Option<String> {
    if a.datatype.class != 3 {
        return None;
    }
    Some(
        String::from_utf8_lossy(&a.data)
            .trim_end_matches('\0')
            .trim()
            .to_string(),
    )
}

fn attr_f64(a: &Hdf5Attribute) -> Option<f64> {
    let be = a.datatype.endian == Endian::Be;
    match a.datatype.class {
        1 => match a.datatype.size {
            4 if a.data.len() >= 4 => {
                let b: [u8; 4] = a.data[0..4].try_into().ok()?;
                Some(if be {
                    f32::from_be_bytes(b) as f64
                } else {
                    f32::from_le_bytes(b) as f64
                })
            }
            8 if a.data.len() >= 8 => {
                let b: [u8; 8] = a.data[0..8].try_into().ok()?;
                Some(if be {
                    f64::from_be_bytes(b)
                } else {
                    f64::from_le_bytes(b)
                })
            }
            _ => None,
        },
        0 => match a.datatype.size {
            1 if !a.data.is_empty() => Some(if a.datatype.signed {
                a.data[0] as i8 as f64
            } else {
                a.data[0] as f64
            }),
            2 if a.data.len() >= 2 => {
                let b: [u8; 2] = a.data[0..2].try_into().ok()?;
                Some(if a.datatype.signed {
                    (if be {
                        i16::from_be_bytes(b)
                    } else {
                        i16::from_le_bytes(b)
                    }) as f64
                } else {
                    (if be {
                        u16::from_be_bytes(b)
                    } else {
                        u16::from_le_bytes(b)
                    }) as f64
                })
            }
            4 if a.data.len() >= 4 => {
                let b: [u8; 4] = a.data[0..4].try_into().ok()?;
                Some(if a.datatype.signed {
                    (if be {
                        i32::from_be_bytes(b)
                    } else {
                        i32::from_le_bytes(b)
                    }) as f64
                } else {
                    (if be {
                        u32::from_be_bytes(b)
                    } else {
                        u32::from_le_bytes(b)
                    }) as f64
                })
            }
            8 if a.data.len() >= 8 => {
                let b: [u8; 8] = a.data[0..8].try_into().ok()?;
                Some(if a.datatype.signed {
                    (if be {
                        i64::from_be_bytes(b)
                    } else {
                        i64::from_le_bytes(b)
                    }) as f64
                } else {
                    (if be {
                        u64::from_be_bytes(b)
                    } else {
                        u64::from_le_bytes(b)
                    }) as f64
                })
            }
            _ => None,
        },
        _ => None,
    }
}

fn file_attr_text(file: &Hdf5File, path: &str, key: &str) -> Option<String> {
    attr_text(file.attribute(path, key)?)
}

fn file_attr_f64(file: &Hdf5File, path: &str, key: &str) -> Option<f64> {
    attr_f64(file.attribute(path, key)?)
}

fn note_text(note: &Hdf5Note) -> String {
    format!("{note:?}")
}

fn member_from_zip(bytes: &[u8]) -> Result<(String, Vec<u8>), String> {
    let mut found: Option<(String, Vec<u8>)> = None;
    let seen = zip_members(bytes, |name, data| {
        if found.is_none() && name.to_ascii_lowercase().ends_with(".nc") {
            found = Some((name.to_string(), data.to_vec()));
        }
    })
    .ok_or_else(|| "the archive carries no readable zip directory".to_string())?;
    if seen == 0 {
        return Err("the zip directory carries no member".to_string());
    }
    found.ok_or_else(|| "the archive carries no .nc member".to_string())
}

struct Axis {
    values: Vec<f64>,
}

fn axis_var(file: &Hdf5File, pred: &dyn Fn(&str, Option<&str>) -> bool) -> Option<String> {
    let root = file.root().ok()?;
    for link in &root.links {
        if link.addr == u64::MAX {
            continue;
        }
        let Ok(obj) = file.resolve(&link.name) else {
            continue;
        };
        if obj.dataspace.as_ref().is_some_and(|d| d.dims.len() == 1)
            && pred(
                &link.name,
                file_attr_text(file, &link.name, "standard_name").as_deref(),
            )
        {
            return Some(link.name.clone());
        }
    }
    None
}

fn read_axis(file: &Hdf5File, name: &str) -> Result<Axis, String> {
    let (_, ds, dt) = file
        .dataset(name)
        .map_err(|e| format!("{name}: dataset absent ({})", note_text(&e)))?;
    if ds.dims.len() != 1 {
        return Err(format!("{name}: rank {} is not one", ds.dims.len()));
    }
    let values = if dt.class == 1 && dt.size == 4 {
        file.read_f32_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
            .into_iter()
            .map(|v| v as f64)
            .collect()
    } else {
        file.read_f64_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
    };
    Ok(Axis { values })
}

struct FluxVar {
    values: Vec<f64>,
}

fn find_flux_var(file: &Hdf5File, nlat: usize, nlon: usize) -> Result<(String, Vec<u64>), String> {
    for name in ["fluxes", "emissions", "emission"] {
        if let Ok((_, ds, _)) = file.dataset(name) {
            if ds.dims.len() == 2 || ds.dims.len() == 3 {
                return Ok((name.to_string(), ds.dims.clone()));
            }
        }
    }
    let root = file
        .root()
        .map_err(|e| format!("root absent ({})", note_text(&e)))?;
    for link in &root.links {
        if link.addr == u64::MAX {
            continue;
        }
        let Ok((_, ds, _)) = file.dataset(&link.name) else {
            continue;
        };
        if ds.dims.len() == 2 && ds.dims[0] as usize == nlat && ds.dims[1] as usize == nlon {
            return Ok((link.name.clone(), ds.dims.clone()));
        }
    }
    Err(format!(
        "no flux dataset with shape [nlat={nlat}, nlon={nlon}] or [nt, nlat, nlon] in the header"
    ))
}

fn read_flux_var(file: &Hdf5File, name: &str, dims: &[u64]) -> Result<FluxVar, String> {
    let (_, _, dt) = file
        .dataset(name)
        .map_err(|e| format!("{name}: dataset absent ({})", note_text(&e)))?;
    let units = match file_attr_text(file, name, "units") {
        Some(value) => value,
        None => String::new(),
    };
    if !(units.contains("kg") && units.contains("m-2") && units.contains("s-1"))
        && !(units.contains("kg") && units.contains("m2") && units.contains("s"))
    {
        return Err(format!(
            "{name}: units '{units}' are not the SO2 emission flux kg m-2 s-1"
        ));
    }
    let values = if dt.class == 1 && dt.size == 4 {
        file.read_f32_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
            .into_iter()
            .map(|v| v as f64)
            .collect()
    } else if dt.class == 1 && dt.size == 8 {
        file.read_f64_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
    } else {
        return Err(format!(
            "{name}: datatype class {} size {} is not float",
            dt.class, dt.size
        ));
    };
    let expected: usize = dims.iter().fold(1usize, |a, d| a * (*d as usize));
    if values.len() != expected {
        return Err(format!(
            "{name}: {} values against {expected} cells",
            values.len()
        ));
    }
    let _ = units;
    Ok(FluxVar { values })
}

fn unix_to_tdb(unix: f64) -> Result<f64, String> {
    let lsk = embedded_lsk().ok_or_else(|| {
        "the embedded naif0012.tls stays unread — the epoch stays untranslated".to_string()
    })?;
    lsk.unix_to_tdb(unix)
        .ok_or_else(|| format!("Unix {unix} stays untranslated to TDB"))
}

fn time_axis(file: &Hdf5File, nt: usize) -> Result<Vec<f64>, String> {
    let Some(name) = axis_var(file, &|n, _| n.eq_ignore_ascii_case("time")) else {
        return Err("rank-3 flux dataset carries no time coordinate".to_string());
    };
    let units =
        file_attr_text(file, &name, "units").ok_or_else(|| format!("{name}: units absent"))?;
    let raw = read_axis(file, &name)?.values;
    if raw.len() != nt {
        return Err(format!("{name}: {} values against nt={nt}", raw.len()));
    }
    let mut out = Vec::with_capacity(nt);
    for v in raw {
        let unix = cf_time_unix_seconds(&units, v)
            .ok_or_else(|| format!("{name}: time '{units}' value {v} stays unread"))?;
        out.push(unix_to_tdb(unix)?);
    }
    Ok(out)
}

fn year_unix(year: f64) -> Result<f64, String> {
    if !year.is_finite() || year.fract() != 0.0 || !(1800.0..=2200.0).contains(&year) {
        return Err(format!("year {year} is not a calendar year"));
    }
    let days = days_from_civil(year as i64, 1, 1)
        .ok_or_else(|| format!("year {year} stays uncompiled"))?;
    Ok(days as f64 * SECS_PER_DAY)
}

fn fixed_year_time(file: &Hdf5File, var: &str) -> Result<f64, String> {
    let year = file_attr_f64(file, var, "year")
        .or_else(|| file_attr_f64(file, "", "year"))
        .or_else(|| {
            file_attr_text(file, var, "year")
                .or_else(|| file_attr_text(file, "", "year"))
                .and_then(|s| s.trim().parse::<f64>().ok())
        })
        .ok_or_else(|| format!("{var}: no time coordinate and no numeric 'year' attribute"))?;
    unix_to_tdb(year_unix(year)?)
}

pub fn parse_raw(bytes: &[u8]) -> Result<Vec<GeoRec>, String> {
    let nc = if bytes.starts_with(&[0x89, b'H', b'D', b'F', 0x0d, 0x0a, 0x1a, 0x0a]) {
        bytes.to_vec()
    } else if bytes.starts_with(b"PK\x03\x04") {
        member_from_zip(bytes)?.1
    } else {
        return Err(format!(
            "{} B carry neither the HDF5 signature nor a zip member",
            bytes.len()
        ));
    };
    let file = Hdf5File::parse(&nc)
        .map_err(|e| format!("HDF5 parse void ({})", note_text(&e)))?;
    let lat_name = axis_var(&file, &|n, std| {
        n.eq_ignore_ascii_case("lat")
            || n.eq_ignore_ascii_case("latitude")
            || std == Some("latitude")
    })
    .ok_or_else(|| "no latitude coordinate axis in the header".to_string())?;
    let lon_name = axis_var(&file, &|n, std| {
        n.eq_ignore_ascii_case("lon")
            || n.eq_ignore_ascii_case("longitude")
            || std == Some("longitude")
    })
    .ok_or_else(|| "no longitude coordinate axis in the header".to_string())?;
    let lat = read_axis(&file, &lat_name)?;
    let lon = read_axis(&file, &lon_name)?;
    let (var_name, dims) = find_flux_var(&file, lat.values.len(), lon.values.len())?;
    let (nt, nlat, nlon) = match dims.as_slice() {
        [a, b] => {
            if *a as usize != lat.values.len() || *b as usize != lon.values.len() {
                return Err(format!(
                    "{var_name}: dims [{a},{b}] do not match lat {} lon {}",
                    lat.values.len(),
                    lon.values.len()
                ));
            }
            (1usize, *a as usize, *b as usize)
        }
        [t, a, b] => {
            if *a as usize != lat.values.len() || *b as usize != lon.values.len() {
                return Err(format!(
                    "{var_name}: dims [{t},{a},{b}] are not [time, lat={}, lon={}]",
                    lat.values.len(),
                    lon.values.len()
                ));
            }
            (*t as usize, *a as usize, *b as usize)
        }
        _ => {
            return Err(format!(
                "{var_name}: rank {} is neither 2 nor 3",
                dims.len()
            ));
        }
    };
    let times = if dims.len() == 2 {
        vec![fixed_year_time(&file, &var_name)?]
    } else {
        time_axis(&file, nt)?
    };
    let flux = read_flux_var(&file, &var_name, &dims)?;
    let fill = file_attr_f64(&file, &var_name, "_FillValue")
        .or_else(|| file_attr_f64(&file, &var_name, "missing_value"));
    let mut records = Vec::new();
    for ti in 0..nt {
        for li in 0..nlat {
            for lj in 0..nlon {
                let v = flux.values[ti * nlat * nlon + li * nlon + lj];
                if !v.is_finite() || fill.is_some_and(|f| v == f) {
                    continue;
                }
                let Some((&lat_v, &lon_v)) = lat.values.get(li).zip(lon.values.get(lj)) else {
                    continue;
                };
                if !lat_v.is_finite() || !lon_v.is_finite() {
                    continue;
                }
                records.push(GeoRec {
                    t: times[ti],
                    lat: lat_v,
                    lon: lon_v,
                    alt: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    val: v,
                    comp: COMP_SO2,
                    station: 0,
                });
            }
        }
    }
    if records.is_empty() {
        return Err(format!("{var_name}: no finite emission flux cell"));
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_year_epoch_is_january_first_unix() {
        assert_eq!(year_unix(2022.0), Ok(1_640_995_200.0));
        assert_eq!(
            year_unix(2022.5),
            Err("year 2022.5 is not a calendar year".to_string())
        );
    }

    #[test]
    fn foreign_bytes_are_refused() {
        assert!(parse_raw(b"PK\x03\x04").is_err());
        assert!(parse_raw(b"not hdf5").is_err());
    }
}
