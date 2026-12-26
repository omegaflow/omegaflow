use crate::archivar::hapi_csv::parse_iso_seconds;
use crate::archivar::json::{JsonVal, jnum, jpath_val, jstr, parse_json};
use crate::archivar::{Aperture, FieldConfig};

pub const MAGIC: [u8; 4] = *b"CRTI";
pub const HEADER_BYTES: usize = 8;
pub const FIELDS: usize = 4;
pub const RECORD_BYTES: usize = FIELDS * 8;

pub const COMP_ROTI: u32 = 0;

pub const IMPC_ROTI_NAME: &str = "impc_roti_tecu_min";

const COLUMNS: &[(u32, &str, &str)] = &[(COMP_ROTI, "cdaweb_roti_tecu_min", "TECU/min")];

#[derive(Clone, Debug, PartialEq)]
pub struct CdawebRotiRecord {
    pub t_unix: f64,
    pub lat: f64,
    pub lon: f64,
    pub roti_tecu_min: f64,
}

pub fn parse_bin(bytes: &[u8]) -> Option<Vec<CdawebRotiRecord>> {
    if bytes.len() < HEADER_BYTES || bytes[0..4] != MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != HEADER_BYTES + n * RECORD_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = HEADER_BYTES;
    for _ in 0..n {
        let lat = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let lon = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let t_unix = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let roti_tecu_min = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        if !lat.is_finite() || !lon.is_finite() || !t_unix.is_finite() || !roti_tecu_min.is_finite()
        {
            return None;
        }
        out.push(CdawebRotiRecord {
            t_unix,
            lat,
            lon,
            roti_tecu_min,
        });
    }
    Some(out)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn impc_roti_component_name(comp: u32) -> Option<&'static str> {
    (comp == COMP_ROTI).then_some(IMPC_ROTI_NAME)
}

fn named_column(name: &str, unit: &str, tau: f64) -> Option<FieldConfig> {
    Some(FieldConfig {
        key: name.to_string(),
        name: name.to_string(),
        band_id: None,
        tau,
        tau_src: crate::archivar::types::TauSource::Measured,
        unit: unit.to_string(),
        freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
        bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
        fold: None,
        aperture: Aperture::None,
    })
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    COLUMNS
        .iter()
        .filter_map(|(_, name, unit)| named_column(name, unit, tau))
        .collect()
}

pub fn impc_roti_declared_fields(tau: f64) -> Vec<FieldConfig> {
    COLUMNS
        .iter()
        .filter_map(|(_, _, unit)| named_column(IMPC_ROTI_NAME, unit, tau))
        .collect()
}

struct ImpcGrid {
    min_lat: f64,
    max_lat: f64,
    delta_lat: f64,
    min_lon: f64,
    max_lon: f64,
    delta_lon: f64,
}

fn impc_coverage(root: &JsonVal) -> Option<ImpcGrid> {
    Some(ImpcGrid {
        min_lat: jnum(root, "metadata.spatial_coverage.min_lat")?,
        max_lat: jnum(root, "metadata.spatial_coverage.max_lat")?,
        delta_lat: jnum(root, "metadata.spatial_coverage.delta_lat")?,
        min_lon: jnum(root, "metadata.spatial_coverage.min_lon")?,
        max_lon: jnum(root, "metadata.spatial_coverage.max_lon")?,
        delta_lon: jnum(root, "metadata.spatial_coverage.delta_lon")?,
    })
}

fn impc_bin_count(min: f64, max: f64, delta: f64) -> Option<usize> {
    if !delta.is_finite() || delta <= 0.0 {
        return None;
    }
    let n = ((max - min) / delta).round();
    if n.is_finite() && n >= 1.0 {
        Some(n as usize)
    } else {
        None
    }
}

fn impc_latitude(j: usize, m: &ImpcGrid) -> f64 {
    m.min_lat + (j as f64 + 0.5) * m.delta_lat
}

fn impc_longitude(i: usize, m: &ImpcGrid) -> f64 {
    m.min_lon + (i as f64 + 0.5) * m.delta_lon
}

pub fn parse_impc_records(bytes: &[u8]) -> Option<Vec<CdawebRotiRecord>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let root = parse_json(text)?;
    let meta = impc_coverage(&root)?;
    let n_lat = impc_bin_count(meta.min_lat, meta.max_lat, meta.delta_lat)?;
    let n_lon = impc_bin_count(meta.min_lon, meta.max_lon, meta.delta_lon)?;
    let start = jstr(&root, "metadata.temporal_coverage.start_time")?;
    let t_unix = parse_iso_seconds(&start)?;
    let rows = match jpath_val(&root, "data")? {
        JsonVal::Arr(a) => a,
        _ => return None,
    };
    let cols = match rows.first() {
        Some(JsonVal::Arr(a)) => a.len(),
        _ => return None,
    };
    let lon_first = rows.len() == n_lon && cols == n_lat;
    let lat_first = rows.len() == n_lat && cols == n_lon;
    if !lon_first && !lat_first {
        return None;
    }
    let mut out: Vec<CdawebRotiRecord> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let JsonVal::Arr(cells) = row else {
            continue;
        };
        for (j, cell) in cells.iter().enumerate() {
            let JsonVal::Num(value) = cell else {
                continue;
            };
            if !value.is_finite() {
                continue;
            }
            let (lat_idx, lon_idx) = if lon_first { (j, i) } else { (i, j) };
            if lat_idx >= n_lat || lon_idx >= n_lon {
                continue;
            }
            out.push(CdawebRotiRecord {
                t_unix,
                lat: impc_latitude(lat_idx, &meta),
                lon: impc_longitude(lon_idx, &meta),
                roti_tecu_min: *value,
            });
        }
    }
    if out.is_empty() {
        return None;
    }
    out.sort_by(|a, b| {
        a.t_unix
            .total_cmp(&b.t_unix)
            .then(a.lat.total_cmp(&b.lat))
            .then(a.lon.total_cmp(&b.lon))
    });
    Some(out)
}

pub fn parse_impc_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_impc_records(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        out.push((t, r.roti_tecu_min, COMP_ROTI));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_bin(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        out.push((t, r.roti_tecu_min, COMP_ROTI));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(records: &[[f64; FIELDS]]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&(records.len() as u32).to_le_bytes());
        for r in records {
            for v in r {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn roundtrip_holds_for_the_compiler_layout() {
        let records = [
            [-90.0, -180.0, 1_354_416_000.0, 1.5],
            [87.5, 175.0, 1_354_416_900.0, 0.0],
        ];
        let parsed = parse_bin(&pack(&records)).expect("bin parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].lat, -90.0);
        assert_eq!(parsed[0].lon, -180.0);
        assert_eq!(parsed[0].t_unix, 1_354_416_000.0);
        assert_eq!(parsed[0].roti_tecu_min, 1.5);
        assert_eq!(parsed[1].roti_tecu_min, 0.0);
    }

    #[test]
    fn foreign_magic_and_short_body_are_void() {
        assert!(parse_bin(b"XXXX").is_none());
        assert!(parse_bin(b"CRTI").is_none());
        let good = pack(&[[0.0; FIELDS]]);
        assert!(parse_bin(&good[..good.len() - 1]).is_none());
    }

    #[test]
    fn an_absent_value_is_never_a_fabricated_zero() {
        let mut bytes = pack(&[[1.0, 2.0, 100.0, 3.0]]);
        let roti = 8 + 24;
        bytes[roti..roti + 8].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(parse_bin(&bytes).is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_ROTI), Some("cdaweb_roti_tecu_min"));
        assert_eq!(component_name(1), None);
        let fields = declared_fields(900.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "cdaweb_roti_tecu_min");
        assert_eq!(fields[0].unit, "TECU/min");
    }

    #[test]
    fn parse_series_maps_every_record_to_the_one_component() {
        let bytes = pack(&[
            [10.0, 20.0, 1_354_416_000.0, 1.5],
            [10.0, 21.0, 1_354_416_900.0, 0.0],
        ]);
        let series = parse_series(&bytes).expect("series parses");
        assert_eq!(series.len(), 2);
        assert!(series.iter().all(|(_, _, c)| *c == COMP_ROTI));
    }

    #[test]
    fn raw_impc_json_grid_parses_centres_and_values() {
        let json = r#"{
            "metadata": {
                "spatial_coverage": {
                    "min_lat": -2.0, "max_lat": 2.0, "delta_lat": 2.0,
                    "min_lon": 0.0, "max_lon": 4.0, "delta_lon": 2.0
                },
                "temporal_coverage": {"start_time": "2022-12-01T00:00:00Z"}
            },
            "data": [[1.5, 0.0], [2.5, 4.0]]
        }"#;
        let records = parse_impc_records(json.as_bytes()).expect("raw IMPC JSON parses");
        assert_eq!(records.len(), 4);
        assert_eq!(records[0].lat, -1.0);
        assert_eq!(records[0].lon, 1.0);
        assert_eq!(records[0].roti_tecu_min, 1.5);
        assert_eq!(records[0].t_unix, 1_669_852_800.0);
        assert_eq!(records[3].lat, 1.0);
        assert_eq!(records[3].lon, 3.0);
        assert_eq!(records[3].roti_tecu_min, 4.0);
        let series = parse_impc_series(json.as_bytes()).expect("raw IMPC series parses");
        assert_eq!(series.len(), 4);
        assert!(series.iter().all(|(_, _, c)| *c == COMP_ROTI));
        assert!(parse_impc_records(b"CRTI").is_none());
    }
}
