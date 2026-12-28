use crate::archivar::geo::{COMP_ESACCI_SST, GeoRec};
use crate::archivar::hdf5::{
    Endian, Hdf5Attribute, Hdf5Datatype, Hdf5File, decode_f32, decode_f64,
};
use crate::archivar::lsk::days_from_civil;
use crate::archivar::netcdf::{NetcdfAttr, NetcdfFile, NetcdfType, NetcdfVar};

const HDF5_MAGIC: [u8; 8] = [0x89, b'H', b'D', b'F', 0x0d, 0x0a, 0x1a, 0x0a];

#[derive(Clone, Copy, Debug)]
pub struct RawScan {
    pub n_lat: usize,
    pub n_lon: usize,
    pub sampled: usize,
    pub kept: usize,
}

#[derive(Clone)]
enum Kind {
    Hdf(Hdf5Datatype),
    Cdf(NetcdfType),
}

struct Var {
    raw: Vec<u8>,
    kind: Kind,
    dims: Vec<u64>,
}

impl Var {
    fn len(&self) -> usize {
        self.dims
            .iter()
            .fold(1usize, |a, d| a.saturating_mul(*d as usize))
    }

    fn value(&self, idx: usize) -> Option<f64> {
        match &self.kind {
            Kind::Hdf(dt) => {
                let off = idx.checked_mul(dt.size)?;
                match dt.class {
                    0 => decode_hdf_int(&self.raw, off, dt.size, dt.endian, dt.signed),
                    1 => match dt.size {
                        4 => decode_f32(&self.raw, off, dt.endian).map(|v| v as f64),
                        8 => decode_f64(&self.raw, off, dt.endian),
                        _ => None,
                    },
                    _ => None,
                }
            }
            Kind::Cdf(ty) => {
                let size = ty.size();
                let off = idx.checked_mul(size)?;
                let b = self.raw.get(off..off + size)?;
                match ty {
                    NetcdfType::Byte => Some(b[0] as i8 as f64),
                    NetcdfType::Char => None,
                    NetcdfType::Short => Some(i16::from_be_bytes([b[0], b[1]]) as f64),
                    NetcdfType::Int => Some(i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64),
                    NetcdfType::Float => Some(f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64),
                    NetcdfType::Double => Some(f64::from_be_bytes([
                        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                    ])),
                }
            }
        }
    }
}

struct VarAttrs {
    scale: Option<f64>,
    offset: Option<f64>,
    fill: Option<f64>,
    units: Option<String>,
}

enum Backend<'a> {
    Hdf(Hdf5File<'a>),
    Cdf { file: NetcdfFile, bytes: &'a [u8] },
}

impl Backend<'_> {
    fn load(&self, name: &str) -> Result<(Var, VarAttrs), String> {
        match self {
            Backend::Hdf(file) => {
                let (obj, ds, dt) = file
                    .dataset(name)
                    .map_err(|e| format!("{name}: dataset reads void ({e:?})"))?;
                let count = ds
                    .dims
                    .iter()
                    .try_fold(1usize, |a, d| a.checked_mul(*d as usize))
                    .ok_or_else(|| format!("{name}: dataspace overflows"))?;
                let raw = file
                    .read_dataset(name)
                    .map_err(|e| format!("{name}: read void ({e:?})"))?;
                if raw.len() != count * dt.size {
                    return Err(format!(
                        "{name}: {} B read against {count} cells x {} B",
                        raw.len(),
                        dt.size
                    ));
                }
                let attrs = hdf_attrs(&obj.attrs);
                Ok((
                    Var {
                        raw,
                        kind: Kind::Hdf(dt.clone()),
                        dims: ds.dims.clone(),
                    },
                    attrs,
                ))
            }
            Backend::Cdf { file, bytes } => {
                let v = file
                    .var(name)
                    .ok_or_else(|| format!("{name}: variable absent"))?;
                let shape = file
                    .var_shape(v)
                    .map_err(|e| format!("{name}: shape reads void ({e:?})"))?;
                let start = vec![0usize; shape.len()];
                let count: Vec<usize> = shape.iter().map(|n| *n as usize).collect();
                let raw = file
                    .read_var(bytes, name, &start, &count)
                    .map_err(|e| format!("{name}: read void ({e:?})"))?;
                let attrs = cdf_attrs(file, v);
                Ok((
                    Var {
                        raw,
                        kind: Kind::Cdf(v.nc_type),
                        dims: shape,
                    },
                    attrs,
                ))
            }
        }
    }

    fn time_unix(&self) -> Result<f64, String> {
        let (var, attrs) = self.load("time")?;
        let raw = var
            .value(0)
            .ok_or_else(|| "time: first cell reads void".to_string())?;
        if attrs.fill.is_some_and(|f| raw == f) || !raw.is_finite() {
            return Err("time: first cell is fill or non-finite".to_string());
        }
        let scaled = apply_scale(raw, attrs.scale, attrs.offset)
            .ok_or_else(|| "time: scaled value reads void".to_string())?;
        let units = attrs
            .units
            .as_deref()
            .ok_or_else(|| "time carries no units string".to_string())?;
        let epoch =
            units_epoch_unix(units).ok_or_else(|| format!("time units '{units}' parse void"))?;
        Ok(epoch + scaled)
    }
}

fn apply_scale(raw: f64, scale: Option<f64>, offset: Option<f64>) -> Option<f64> {
    let mut v = raw;
    if let Some(s) = scale {
        v *= s;
    }
    if let Some(o) = offset {
        v += o;
    }
    v.is_finite().then_some(v)
}

fn decode_hdf_int(
    data: &[u8],
    off: usize,
    size: usize,
    endian: Endian,
    signed: bool,
) -> Option<f64> {
    let be = endian == Endian::Be;
    match size {
        1 => data
            .get(off)
            .map(|&b| if signed { b as i8 as f64 } else { b as f64 }),
        2 => {
            let b: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
            let v = if be {
                u16::from_be_bytes(b)
            } else {
                u16::from_le_bytes(b)
            };
            Some(if signed { v as i16 as f64 } else { v as f64 })
        }
        4 => {
            let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
            let v = if be {
                u32::from_be_bytes(b)
            } else {
                u32::from_le_bytes(b)
            };
            Some(if signed { v as i32 as f64 } else { v as f64 })
        }
        8 => {
            let b: [u8; 8] = data.get(off..off + 8)?.try_into().ok()?;
            let v = if be {
                u64::from_be_bytes(b)
            } else {
                u64::from_le_bytes(b)
            };
            Some(if signed { v as i64 as f64 } else { v as f64 })
        }
        _ => None,
    }
}

fn hdf_attr_number(a: &Hdf5Attribute) -> Option<f64> {
    match a.datatype.class {
        0 => decode_hdf_int(
            &a.data,
            0,
            a.datatype.size,
            a.datatype.endian,
            a.datatype.signed,
        ),
        1 => match a.datatype.size {
            4 => decode_f32(&a.data, 0, a.datatype.endian).map(|v| v as f64),
            8 => decode_f64(&a.data, 0, a.datatype.endian),
            _ => None,
        },
        _ => None,
    }
}

fn hdf_attr_text(a: &Hdf5Attribute) -> Option<String> {
    if !(a.datatype.class == 3 || (a.datatype.class == 9 && a.datatype.vlen_is_string)) {
        return None;
    }
    let mut bytes = a.data.clone();
    while bytes.last().is_some_and(|&b| b == 0 || b == b' ') {
        bytes.pop();
    }
    String::from_utf8(bytes).ok()
}

fn hdf_attrs(attrs: &[Hdf5Attribute]) -> VarAttrs {
    let find = |name: &str| attrs.iter().find(|a| a.name == name);
    VarAttrs {
        scale: find("scale_factor").and_then(hdf_attr_number),
        offset: find("add_offset").and_then(hdf_attr_number),
        fill: find("_FillValue")
            .and_then(hdf_attr_number)
            .or_else(|| find("missing_value").and_then(hdf_attr_number)),
        units: find("units").and_then(hdf_attr_text),
    }
}

fn cdf_attr_find<'a>(v: &'a NetcdfVar, name: &str) -> Option<&'a NetcdfAttr> {
    v.attrs.iter().find(|a| a.name == name)
}

fn cdf_attrs(nc: &NetcdfFile, v: &NetcdfVar) -> VarAttrs {
    VarAttrs {
        scale: cdf_attr_find(v, "scale_factor").and_then(|a| nc.attr_num(a)),
        offset: cdf_attr_find(v, "add_offset").and_then(|a| nc.attr_num(a)),
        fill: cdf_attr_find(v, "_FillValue")
            .and_then(|a| nc.attr_num(a))
            .or_else(|| cdf_attr_find(v, "missing_value").and_then(|a| nc.attr_num(a))),
        units: cdf_attr_find(v, "units").and_then(|a| nc.attr_text(a)),
    }
}

pub fn units_epoch_unix(units: &str) -> Option<f64> {
    let rest = units.trim().strip_prefix("seconds since ")?;
    let rb = rest.as_bytes();
    if rb.len() < 19 {
        return None;
    }
    if rb.get(4) != Some(&b'-') || rb.get(7) != Some(&b'-') {
        return None;
    }
    let year: i64 = rest.get(0..4)?.parse().ok()?;
    let month: i64 = rest.get(5..7)?.parse().ok()?;
    let day: i64 = rest.get(8..10)?.parse().ok()?;
    if rb.get(10) != Some(&b' ') || rb.get(13) != Some(&b':') || rb.get(16) != Some(&b':') {
        return None;
    }
    let hour: i64 = rest.get(11..13)?.parse().ok()?;
    let minute: i64 = rest.get(14..16)?.parse().ok()?;
    let sec_text = rest.get(17..)?.trim().trim_end_matches('Z');
    let sec: f64 = sec_text.parse().ok()?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0.0..61.0).contains(&sec) {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    Some(days as f64 * 86400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0 + sec)
}

pub fn scan_raw<F>(
    bytes: &[u8],
    anchor_unix: Option<f64>,
    stride: usize,
    mut emit: F,
) -> Result<RawScan, String>
where
    F: FnMut(GeoRec),
{
    if stride == 0 {
        return Err("stride carries no positive sampling step".to_string());
    }
    let backend = if bytes.starts_with(&HDF5_MAGIC) {
        Backend::Hdf(
            Hdf5File::parse(bytes).map_err(|e| format!("netcdf4/hdf5 parses void ({e:?})"))?,
        )
    } else if bytes.starts_with(b"CDF") {
        let file =
            NetcdfFile::parse(bytes).map_err(|e| format!("netcdf classic parses void ({e:?})"))?;
        Backend::Cdf { file, bytes }
    } else {
        return Err("raw bytes carry neither NetCDF classic nor NetCDF4/HDF5 magic".to_string());
    };

    let (lat, lat_attrs) = backend.load("lat")?;
    let (lon, lon_attrs) = backend.load("lon")?;
    let (sst, sst_attrs) = backend.load("analysed_sst")?;
    let n_lat = lat.len();
    let n_lon = lon.len();
    let n_sst = sst.len();
    let n_grid = n_lat
        .checked_mul(n_lon)
        .ok_or_else(|| "the grid shape overflows".to_string())?;
    if n_sst != n_grid {
        return Err(format!(
            "the grid shape reads void — {n_lat} lat, {n_lon} lon, {n_sst} analysed_sst cells"
        ));
    }
    let scale = sst_attrs
        .scale
        .filter(|v| v.is_finite() && *v != 0.0)
        .ok_or_else(|| {
            "analysed_sst carries no finite non-zero scale_factor — the values stay unmeasured"
                .to_string()
        })?;
    let offset = sst_attrs.offset.filter(|v| v.is_finite()).ok_or_else(|| {
        "analysed_sst carries no finite add_offset — the values stay unmeasured".to_string()
    })?;
    let unix = match anchor_unix {
        Some(a) if a.is_finite() => a,
        Some(_) => return Err("the anchor reads void".to_string()),
        None => backend.time_unix()?,
    };
    let lsk = crate::archivar::embedded_lsk()
        .ok_or_else(|| "the embedded naif0012.tls stays unread".to_string())?;
    let tdb = lsk
        .unix_to_tdb(unix)
        .ok_or_else(|| "the time anchor reads void on the TDB axis".to_string())?;

    let mut sampled = 0usize;
    let mut kept = 0usize;
    let mut i = 0usize;
    while i < n_lat {
        let Some(lat_raw) = lat.value(i) else {
            break;
        };
        if !lat_raw.is_finite() {
            i += stride;
            continue;
        }
        let Some(lat_v) = apply_scale(lat_raw, lat_attrs.scale, lat_attrs.offset) else {
            i += stride;
            continue;
        };
        let mut j = 0usize;
        while j < n_lon {
            let Some(lon_raw) = lon.value(j) else {
                break;
            };
            if !lon_raw.is_finite() {
                j += stride;
                continue;
            }
            let Some(lon_v) = apply_scale(lon_raw, lon_attrs.scale, lon_attrs.offset) else {
                j += stride;
                continue;
            };
            let Some(raw_v) = sst.value(i * n_lon + j) else {
                break;
            };
            sampled += 1;
            let filled = sst_attrs.fill.is_some_and(|f| raw_v == f);
            let Some(val) = apply_scale(raw_v, Some(scale), Some(offset)) else {
                j += stride;
                continue;
            };
            if !filled && lat_v.is_finite() && lon_v.is_finite() && val.is_finite() && val > 0.0 {
                emit(GeoRec {
                    t: tdb,
                    lat: lat_v,
                    lon: lon_v,
                    alt: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    val,
                    comp: COMP_ESACCI_SST,
                    station: 0,
                });
                kept += 1;
            }
            j += stride;
        }
        i += stride;
    }
    Ok(RawScan {
        n_lat,
        n_lon,
        sampled,
        kept,
    })
}

pub fn parse_raw_anchored(
    bytes: &[u8],
    anchor_unix: Option<f64>,
    stride: usize,
) -> Result<Vec<GeoRec>, String> {
    let mut out = Vec::new();
    let scan = scan_raw(bytes, anchor_unix, stride, |rec| out.push(rec))?;
    if scan.kept == 0 {
        return Err(format!(
            "no measured cell left the read ({} sampled, 0 kept) — 0 honored",
            scan.sampled
        ));
    }
    Ok(out)
}

pub fn parse_raw(bytes: &[u8]) -> Option<Vec<GeoRec>> {
    parse_raw_anchored(bytes, None, 1).ok()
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

    let lat_data: Vec<u8> = [-30.0f64, 45.0]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let lon_data: Vec<u8> = [10.0f64, 20.0]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let time_data = 0.0f64.to_be_bytes().to_vec();
    let sst_data: Vec<u8> = [1825i16, -32768, 2760, 1500]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();

    let vars: [(&str, &[u32], u32, Vec<(&str, u32, Vec<u8>)>, &Vec<u8>); 4] = [
        (
            "time",
            &[0],
            6,
            vec![("units", 2, b"seconds since 2000-01-01 00:00:00".to_vec())],
            &time_data,
        ),
        ("lat", &[1], 6, vec![], &lat_data),
        ("lon", &[2], 6, vec![], &lon_data),
        (
            "analysed_sst",
            &[1, 2],
            3,
            vec![
                ("_FillValue", 3, (-32768i16).to_be_bytes().to_vec()),
                ("scale_factor", 5, 0.01f32.to_be_bytes().to_vec()),
                ("add_offset", 5, 273.15f32.to_be_bytes().to_vec()),
            ],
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
    use crate::archivar::hdf5::Hdf5Dataspace;

    #[test]
    fn classic_netcdf_grid_reads_scaled_values_and_skips_fill() {
        let bytes = classic_fixture();
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let expected_t = lsk.unix_to_tdb(946_684_800.0).unwrap();
        let recs = parse_raw(&bytes).expect("raw classic netcdf parses");
        assert_eq!(recs.len(), 3);
        assert_eq!(recs[0].lat, -30.0);
        assert_eq!(recs[0].lon, 10.0);
        assert!((recs[0].val - 291.4).abs() < 1e-4);
        assert_eq!(recs[1].lat, 45.0);
        assert_eq!(recs[1].lon, 10.0);
        assert!((recs[1].val - 300.75).abs() < 1e-4);
        assert_eq!(recs[2].lat, 45.0);
        assert_eq!(recs[2].lon, 20.0);
        assert!((recs[2].val - 288.15).abs() < 1e-4);
        assert!(recs.iter().all(|r| r.comp == COMP_ESACCI_SST));
        assert!(recs.iter().all(|r| (r.t - expected_t).abs() < 1e-6));
    }

    #[test]
    fn stride_samples_the_grid_and_rejects_non_netcdf_bytes() {
        let bytes = classic_fixture();
        let recs = parse_raw_anchored(&bytes, None, 2).expect("stride 2 parses");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].lat, -30.0);
        assert_eq!(recs[0].lon, 10.0);
        assert!((recs[0].val - 291.4).abs() < 1e-4);
        assert!(scan_raw(b"ESS1\0\0\0\0", None, 1, |_| {}).is_err());
    }

    #[test]
    fn hdf5_attribute_reads_float_and_signed_int() {
        let f32_attr = Hdf5Attribute {
            name: "scale_factor".to_string(),
            datatype: Hdf5Datatype {
                class: 1,
                size: 4,
                endian: Endian::Le,
                signed: true,
                ..Hdf5Datatype::flat_f64()
            },
            dataspace: Hdf5Dataspace { dims: Vec::new() },
            data: 0.01f32.to_le_bytes().to_vec(),
        };
        let i16_attr = Hdf5Attribute {
            name: "_FillValue".to_string(),
            datatype: Hdf5Datatype {
                class: 0,
                size: 2,
                endian: Endian::Be,
                signed: true,
                ..Hdf5Datatype::flat_f64()
            },
            dataspace: Hdf5Dataspace { dims: Vec::new() },
            data: (-32768i16).to_be_bytes().to_vec(),
        };
        assert_eq!(hdf_attr_number(&f32_attr), Some(0.01f32 as f64));
        assert_eq!(hdf_attr_number(&i16_attr), Some(-32768.0));
    }

    #[test]
    fn units_epoch_parses_the_esacci_clock_and_rejects_malformed() {
        assert_eq!(
            units_epoch_unix("seconds since 1981-01-01 00:00:00"),
            Some(347_155_200.0)
        );
        assert_eq!(
            units_epoch_unix("seconds since 2000-01-01 12:00:00"),
            Some(946_728_000.0)
        );
        assert!(units_epoch_unix("seconds since not-a-date").is_none());
        assert!(units_epoch_unix("hours since 2000-01-01 00:00:00").is_none());
    }
}
