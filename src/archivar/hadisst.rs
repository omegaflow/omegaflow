use crate::archivar::cf_time_unix_seconds;
use crate::archivar::geo::{COMP_HADISST, GeoRec};
use crate::archivar::inflate::gunzip;
use crate::archivar::netcdf::{NetcdfFile, NetcdfType, NetcdfVar};
use crate::lsk::days_from_civil;

const SST_MIN: f64 = -3.0;
const SST_MAX: f64 = 45.0;
const SECS_PER_DAY: f64 = 86400.0;

pub struct HadisstScan {
    pub records: Vec<GeoRec>,
    pub sampled: usize,
    pub nt: usize,
    pub nlat: usize,
    pub nlon: usize,
}

fn attr_text(file: &NetcdfFile, var: &NetcdfVar, name: &str) -> Option<String> {
    var.attrs
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| file.attr_text(a))
}

fn attr_num(file: &NetcdfFile, var: &NetcdfVar, name: &str) -> Option<f64> {
    var.attrs
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| file.attr_num(a))
}

fn scaled_fill(file: &NetcdfFile, name: &str) -> Option<f64> {
    let raw = file.fill_value(name)?;
    let var = file.var(name)?;
    let scale = attr_num(file, var, "scale_factor");
    let offset = attr_num(file, var, "add_offset");
    Some(match (scale, offset) {
        (Some(scale), Some(offset)) => raw * scale + offset,
        (Some(scale), None) => raw * scale,
        _ => raw,
    })
}

fn is_fill(value: f64, fill: Option<f64>) -> bool {
    match fill {
        Some(fill) => (value - fill).abs() <= 1e-9 * fill.abs().max(1.0),
        None => false,
    }
}

fn accept_cell(value: f64, fill: Option<f64>) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    if is_fill(value, fill) {
        return None;
    }
    if value > SST_MIN && value < SST_MAX {
        Some(value)
    } else {
        None
    }
}

fn dim_name<'a>(file: &'a NetcdfFile, var: &NetcdfVar, i: usize) -> Result<&'a str, String> {
    let id = *var
        .dim_ids
        .get(i)
        .ok_or_else(|| format!("dim slot {i} absent on '{}'", var.name))?;
    file.dims
        .get(id)
        .map(|d| d.name.as_str())
        .ok_or_else(|| format!("dim id {id} absent in the header"))
}

fn clock_seconds(token: &str) -> Option<f64> {
    let parts: Vec<&str> = token.trim_end_matches('Z').split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut seconds = 0.0;
    for (i, part) in parts.iter().enumerate() {
        let unit = match i {
            0 => 3600.0,
            1 => 60.0,
            _ => 1.0,
        };
        seconds += part.parse::<f64>().ok()? * unit;
    }
    Some(seconds)
}

fn months_since_unix(units: &str, value: f64) -> Option<f64> {
    let (unit, epoch) = units.split_once(" since ")?;
    if !unit.trim().eq_ignore_ascii_case("months") {
        return None;
    }
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let months = value.floor() as i64;
    if value != months as f64 {
        return None;
    }
    let mut fields = epoch.split_whitespace();
    let date = fields.next()?;
    let mut parts = date.split('-');
    let year = parts.next()?.parse::<i64>().ok()?;
    let month = parts.next()?.parse::<i64>().ok()?;
    let day = parts.next()?.parse::<i64>().ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let total = year * 12 + (month - 1) + months;
    let new_year = total.div_euclid(12);
    let new_month = total.rem_euclid(12) + 1;
    let days = days_from_civil(new_year, new_month, day)?;
    let day_start = match fields.next() {
        Some(token) => days as f64 * SECS_PER_DAY + clock_seconds(token)?,
        None => days as f64 * SECS_PER_DAY,
    };
    Some(day_start)
}

fn time_unix(units: &str, value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    if let Some(unix) = cf_time_unix_seconds(units, value) {
        return Some(unix);
    }
    months_since_unix(units, value)
}

pub fn parse_raw_with_stride(bytes: &[u8], stride: usize) -> Result<HadisstScan, String> {
    if stride == 0 {
        return Err("--stride carries no positive sampling step".to_string());
    }
    let raw_bytes;
    let bytes: &[u8] = if bytes.starts_with(&[0x1f, 0x8b]) {
        raw_bytes = gunzip(bytes).ok_or_else(|| "gzip stream stays unreadable".to_string())?;
        &raw_bytes
    } else {
        bytes
    };
    let file = NetcdfFile::parse(bytes).map_err(|e| format!("netCDF parse {e:?}"))?;
    let sst = file
        .var("sst")
        .ok_or_else(|| "no variable 'sst' in the header".to_string())?;
    if sst.nc_type != NetcdfType::Float {
        return Err(format!(
            "sst carries type {} not float — the values stay unmeasured",
            sst.nc_type.name()
        ));
    }
    let shape: Vec<usize> = file
        .var_shape(sst)
        .map_err(|e| format!("sst shape {e:?}"))?
        .into_iter()
        .map(|n| n as usize)
        .collect();
    let mut dim_names = Vec::with_capacity(sst.dim_ids.len());
    for i in 0..sst.dim_ids.len() {
        dim_names.push(dim_name(&file, sst, i)?.to_string());
    }
    let expected = ["time", "lat|latitude", "lon|longitude"];
    let matched = dim_names.len() == 3
        && dim_names[0] == "time"
        && matches!(dim_names[1].as_str(), "lat" | "latitude")
        && matches!(dim_names[2].as_str(), "lon" | "longitude");
    if !matched {
        return Err(format!("sst dims {dim_names:?} are not {expected:?}"));
    }
    let (nt, nlat, nlon) = (shape[0], shape[1], shape[2]);
    let time_var = file
        .var("time")
        .ok_or_else(|| "no time coordinate in the header".to_string())?;
    let time_units = attr_text(&file, time_var, "units")
        .ok_or_else(|| "'time' carries no units attribute".to_string())?;
    let time_values = file
        .values_numeric(bytes, &dim_names[0])
        .ok_or_else(|| format!("{} carries no numeric values", dim_names[0]))?;
    let lat_values = file
        .values_numeric(bytes, &dim_names[1])
        .ok_or_else(|| format!("{} carries no numeric values", dim_names[1]))?;
    let lon_values = file
        .values_numeric(bytes, &dim_names[2])
        .ok_or_else(|| format!("{} carries no numeric values", dim_names[2]))?;
    if time_values.len() != nt || lat_values.len() != nlat || lon_values.len() != nlon {
        return Err(format!(
            "a coordinate carries {} / {} / {} values against the shape {nt}x{nlat}x{nlon}",
            time_values.len(),
            lat_values.len(),
            lon_values.len()
        ));
    }
    let scale = attr_num(&file, sst, "scale_factor");
    let offset = attr_num(&file, sst, "add_offset");
    let fill = scaled_fill(&file, "sst");
    let mut records = Vec::new();
    let mut sampled = 0usize;
    for ti in 0..nt {
        let Some(unix) = time_unix(&time_units, time_values[ti]) else {
            continue;
        };
        let raw = file
            .read_var(bytes, "sst", &[ti, 0, 0], &[1, nlat, nlon])
            .map_err(|e| format!("sst slab {ti} {e:?}"))?;
        if raw.len() != nlat * nlon * 4 {
            return Err(format!(
                "sst slab {ti} carries {} B against {nlat}x{nlon} float cells",
                raw.len()
            ));
        }
        for li in (0..nlat).step_by(stride) {
            let Some(&lat) = lat_values.get(li) else {
                continue;
            };
            if !lat.is_finite() {
                continue;
            }
            for lj in (0..nlon).step_by(stride) {
                let Some(&lon) = lon_values.get(lj) else {
                    continue;
                };
                if !lon.is_finite() {
                    continue;
                }
                let off = (li * nlon + lj) * 4;
                let Some(bits) = raw
                    .get(off..off + 4)
                    .and_then(|b| <[u8; 4]>::try_from(b).ok())
                    .map(u32::from_be_bytes)
                else {
                    continue;
                };
                sampled += 1;
                let mut v = f32::from_bits(bits) as f64;
                if let Some(scale) = scale {
                    v *= scale;
                }
                if let Some(offset) = offset {
                    v += offset;
                }
                if let Some(val) = accept_cell(v, fill) {
                    records.push(GeoRec {
                        t: unix,
                        lat,
                        lon,
                        alt: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        val,
                        comp: COMP_HADISST,
                        station: 0,
                    });
                }
            }
        }
    }
    Ok(HadisstScan {
        records,
        sampled,
        nt,
        nlat,
        nlon,
    })
}

pub fn parse_raw(bytes: &[u8]) -> Option<Vec<GeoRec>> {
    let scan = parse_raw_with_stride(bytes, 1).ok()?;
    if scan.records.is_empty() {
        None
    } else {
        Some(scan.records)
    }
}

#[cfg(test)]
pub(crate) fn classic_fixture() -> Vec<u8> {
    fn put_u32(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_be_bytes());
    }
    fn pad4(out: &mut Vec<u8>) {
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    fn put_name(out: &mut Vec<u8>, s: &str) {
        put_u32(out, s.len() as u32);
        out.extend_from_slice(s.as_bytes());
        pad4(out);
    }
    fn type_size(tag: u32) -> usize {
        match tag {
            1 | 2 => 1,
            3 => 2,
            4 | 5 => 4,
            _ => 8,
        }
    }
    fn put_attr(out: &mut Vec<u8>, name: &str, tag: u32, raw: &[u8]) {
        put_name(out, name);
        put_u32(out, tag);
        put_u32(out, (raw.len() / type_size(tag)) as u32);
        out.extend_from_slice(raw);
        pad4(out);
    }
    fn put_attrs(out: &mut Vec<u8>, attrs: &[(&str, u32, Vec<u8>)]) {
        put_u32(out, 0x0c);
        put_u32(out, attrs.len() as u32);
        for (name, tag, raw) in attrs {
            put_attr(out, name, *tag, raw);
        }
    }

    let time_data: Vec<u8> = [0.0f64].iter().flat_map(|v| v.to_be_bytes()).collect();
    let lat_data: Vec<u8> = [10.0f64, 20.0]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let lon_data: Vec<u8> = [30.0f64, 40.0]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let sst_data: Vec<u8> = [28.4f32, -1e30f32, -1.8f32, 99.0f32]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let vars: [(&str, &[u32], u32, Vec<(&str, u32, Vec<u8>)>, &Vec<u8>); 4] = [
        (
            "time",
            &[0],
            6,
            vec![("units", 2, b"months since 1870-01-01 00:00:00".to_vec())],
            &time_data,
        ),
        ("lat", &[1], 6, vec![], &lat_data),
        ("lon", &[2], 6, vec![], &lon_data),
        (
            "sst",
            &[0, 1, 2],
            5,
            vec![("_FillValue", 5, (-1e30f32).to_be_bytes().to_vec())],
            &sst_data,
        ),
    ];
    let mut out = Vec::new();
    out.extend_from_slice(b"CDF\x01");
    put_u32(&mut out, 0);
    put_u32(&mut out, 0x0a);
    put_u32(&mut out, 3);
    for (name, len) in [("time", 1u32), ("lat", 2), ("lon", 2)] {
        put_name(&mut out, name);
        put_u32(&mut out, len);
    }
    put_u32(&mut out, 0);
    put_u32(&mut out, 0);
    put_u32(&mut out, 0x0b);
    put_u32(&mut out, 4);
    let mut begins = Vec::new();
    for (name, dims, tag, attrs, data) in &vars {
        put_name(&mut out, name);
        put_u32(&mut out, dims.len() as u32);
        for id in *dims {
            put_u32(&mut out, *id);
        }
        put_attrs(&mut out, attrs);
        put_u32(&mut out, *tag);
        put_u32(&mut out, data.len() as u32);
        begins.push((out.len(), data.len()));
        put_u32(&mut out, 0);
    }
    let mut off = out.len();
    for (pos, data_len) in &begins {
        out[*pos..*pos + 4].copy_from_slice(&(off as u32).to_be_bytes());
        off += *data_len;
        off = (off + 3) & !3;
    }
    let header_len = out.len();
    let pad_to = |out: &mut Vec<u8>| {
        while !(header_len + out.len()).is_multiple_of(4) {
            out.push(0);
        }
    };
    let mut data = Vec::new();
    for (_, _, _, _, chunk) in &vars {
        data.extend_from_slice(chunk);
        pad_to(&mut data);
    }
    out.extend_from_slice(&data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_hadisst_netcdf_filters_fill_and_range() {
        let bytes = classic_fixture();
        let recs = parse_raw(&bytes).expect("raw classic netcdf parses");
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].lat, 10.0);
        assert_eq!(recs[0].lon, 30.0);
        assert!((recs[0].val - 28.4).abs() < 1e-4);
        assert_eq!(recs[1].lat, 20.0);
        assert_eq!(recs[1].lon, 30.0);
        assert!((recs[1].val - (-1.8)).abs() < 1e-4);
        assert_eq!(recs[0].comp, COMP_HADISST);
        assert_eq!(
            recs[0].t,
            days_from_civil(1870, 1, 1).unwrap() as f64 * 86400.0
        );
        assert!(parse_raw(b"ESS1\0\0\0\0").is_none());
    }

    #[test]
    fn gzip_wrapped_netcdf_reads_the_same_values() {
        let raw = classic_fixture();
        let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0];
        let mut body = Vec::new();
        for chunk in raw.chunks(65535) {
            let len = chunk.len() as u16;
            body.push(0);
            body.extend_from_slice(&len.to_le_bytes());
            body.extend_from_slice(&(!len).to_le_bytes());
            body.extend_from_slice(chunk);
        }
        let mut crc = 0xffff_ffffu32;
        for &b in &raw {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        let crc = !crc;
        let size = raw.len() as u32;
        gz.extend_from_slice(&body);
        gz.extend_from_slice(&crc.to_le_bytes());
        gz.extend_from_slice(&size.to_le_bytes());
        let recs = parse_raw(&gz).expect("gzip netcdf parses");
        assert_eq!(recs.len(), 2);
        assert!((recs[0].val - 28.4).abs() < 1e-4);
    }
}
