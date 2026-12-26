use crate::archivar::cdf::{CdfFile, value_present};
use crate::archivar::inflate::zip_members;
use crate::archivar::json::{JsonVal, parse_json};
use crate::archivar::lsk::days_from_civil;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwarmTecRec {
    pub lat: f64,
    pub lon: f64,
    pub radius_km: f64,
    pub t_unix: f64,
    pub vtec: f64,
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

fn records_from_cdf(bytes: &[u8]) -> Option<Vec<SwarmTecRec>> {
    let file = CdfFile::parse(bytes).ok()?;
    let epoch_var = file.var("Timestamp")?;
    let epoch = file.epoch_map(bytes, epoch_var).ok()?;
    let lat = scalar_map(&file, bytes, "Latitude")?;
    let lon = scalar_map(&file, bytes, "Longitude")?;
    let radius = scalar_map(&file, bytes, "Radius")?;
    let vtec = scalar_map(&file, bytes, "Absolute_VTEC")?;
    let mut records = Vec::with_capacity(epoch.len());
    for (rec, t) in &epoch {
        let (Some(&la), Some(&lo), Some(&ra), Some(&vt)) =
            (lat.get(rec), lon.get(rec), radius.get(rec), vtec.get(rec))
        else {
            continue;
        };
        let radius_km = ra / 1000.0;
        let all_present = value_present(*t)
            && value_present(la)
            && value_present(lo)
            && value_present(radius_km)
            && value_present(vt);
        if !all_present || radius_km <= 0.0 {
            continue;
        }
        records.push(SwarmTecRec {
            lat: la,
            lon: lo,
            radius_km,
            t_unix: *t,
            vtec: vt,
        });
    }
    records.sort_by(|a, b| {
        a.t_unix
            .total_cmp(&b.t_unix)
            .then(a.lat.total_cmp(&b.lat))
            .then(a.lon.total_cmp(&b.lon))
            .then(a.radius_km.total_cmp(&b.radius_km))
            .then(a.vtec.total_cmp(&b.vtec))
    });
    Some(records)
}

fn iso_to_unix(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(5..7)?.parse().ok()?;
    let day: i64 = s.get(8..10)?.parse().ok()?;
    let hour: i64 = s.get(11..13)?.parse().ok()?;
    let minute: i64 = s.get(14..16)?.parse().ok()?;
    let second: i64 = s.get(17..19)?.parse().ok()?;
    let days = days_from_civil(year, month, day)?;
    let mut t =
        days as f64 * 86400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0 + second as f64;
    if b.get(19) == Some(&b'.') {
        let mut scale = 10.0;
        for &c in &b[20..] {
            if !c.is_ascii_digit() {
                break;
            }
            t += (c - b'0') as f64 / scale;
            scale *= 10.0;
        }
    }
    Some(t)
}

fn scalar_of(v: &JsonVal) -> Option<f64> {
    match v {
        JsonVal::Num(n) if n.is_finite() => Some(*n),
        JsonVal::Str(s) => s.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
        _ => None,
    }
}

fn time_of(v: &JsonVal) -> Option<f64> {
    match v {
        JsonVal::Num(n) if n.is_finite() => Some(*n),
        JsonVal::Str(s) => {
            let t = s.trim();
            if let Ok(v) = t.parse::<f64>() {
                return v.is_finite().then_some(v);
            }
            iso_to_unix(t)
        }
        _ => None,
    }
}

fn field_index(names: &[String], wanted: &[&str]) -> Option<usize> {
    names.iter().position(|n| {
        let lower = n.trim().to_ascii_lowercase();
        wanted.iter().any(|w| lower == *w)
    })
}

fn row_cell<'a>(row: &'a JsonVal, idx: Option<usize>, name: &str) -> Option<&'a JsonVal> {
    match row {
        JsonVal::Arr(cells) => cells.get(idx?),
        JsonVal::Obj(map) => map.get(name).or_else(|| {
            map.iter().find_map(|(k, v)| {
                if k.eq_ignore_ascii_case(name) {
                    Some(v)
                } else {
                    None
                }
            })
        }),
        _ => None,
    }
}

fn records_from_hapi_json(bytes: &[u8]) -> Option<Vec<SwarmTecRec>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let root = parse_json(text)?;
    let column_rows: Vec<JsonVal>;
    let (param_names, rows) = match &root {
        JsonVal::Obj(map) => {
            if let Some(JsonVal::Arr(rows)) = map.get("data") {
                let names: Vec<String> = match map.get("parameters") {
                    Some(JsonVal::Arr(params)) => params
                        .iter()
                        .filter_map(|p| match p {
                            JsonVal::Str(s) => Some(s.clone()),
                            JsonVal::Obj(m) => match m.get("name") {
                                Some(JsonVal::Str(s)) => Some(s.clone()),
                                _ => None,
                            },
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                (names, rows.as_slice())
            } else {
                let names: Vec<String> = map.keys().cloned().collect();
                let mut columns = 0usize;
                for name in &names {
                    if let Some(JsonVal::Arr(col)) = map.get(name) {
                        columns = columns.max(col.len());
                    }
                }
                if columns == 0 || names.is_empty() {
                    return None;
                }
                column_rows = (0..columns)
                    .map(|i| {
                        let mut row = std::collections::HashMap::new();
                        for name in &names {
                            if let Some(JsonVal::Arr(col)) = map.get(name)
                                && let Some(v) = col.get(i)
                            {
                                row.insert(name.clone(), v.clone());
                            }
                        }
                        JsonVal::Obj(row)
                    })
                    .collect();
                (names, column_rows.as_slice())
            }
        }
        JsonVal::Arr(rows) => (Vec::new(), rows.as_slice()),
        _ => return None,
    };
    if rows.is_empty() {
        return None;
    }
    let obj_keys: Vec<String> = match &rows[0] {
        JsonVal::Obj(map) => map.keys().cloned().collect(),
        _ => Vec::new(),
    };
    let names = if param_names.is_empty() {
        obj_keys
    } else {
        param_names
    };
    let i_time = field_index(&names, &["timestamp", "time", "t"]);
    let i_lat = field_index(&names, &["latitude", "lat"]);
    let i_lon = field_index(&names, &["longitude", "lon"]);
    let i_radius = field_index(&names, &["radius", "r_km", "radius_km"]);
    let i_vtec = field_index(&names, &["absolute_vtec", "vtec"]);
    let mut records = Vec::new();
    for row in rows {
        let (Some(time_val), Some(lat), Some(lon), Some(radius), Some(vtec)) = (
            row_cell(row, i_time, "Timestamp"),
            row_cell(row, i_lat, "Latitude").and_then(scalar_of),
            row_cell(row, i_lon, "Longitude").and_then(scalar_of),
            row_cell(row, i_radius, "Radius").and_then(scalar_of),
            row_cell(row, i_vtec, "Absolute_VTEC").and_then(scalar_of),
        ) else {
            continue;
        };
        let Some(t) = time_of(time_val) else {
            continue;
        };
        let radius_km = radius / 1000.0;
        if !lat.is_finite()
            || !lon.is_finite()
            || !t.is_finite()
            || !vtec.is_finite()
            || radius_km <= 0.0
        {
            continue;
        }
        records.push(SwarmTecRec {
            lat,
            lon,
            radius_km,
            t_unix: t,
            vtec,
        });
    }
    Some(records)
}

pub fn parse_raw(bytes: &[u8]) -> Option<Vec<SwarmTecRec>> {
    if bytes.starts_with(b"PK\x03\x04") {
        let mut cdf: Option<Vec<u8>> = None;
        zip_members(bytes, |name, data| {
            if cdf.is_none() && name.to_ascii_lowercase().ends_with(".cdf") {
                cdf = Some(data.to_vec());
            }
        });
        if let Some(cdf) = cdf {
            return records_from_cdf(&cdf);
        }
        return None;
    }
    if bytes.starts_with(b"CDF") {
        return records_from_cdf(bytes);
    }
    records_from_hapi_json(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hapi_json_rows_keep_measured_position_time_and_vtec() {
        let body = r#"{"parameters":[{"name":"Timestamp"},{"name":"Latitude"},{"name":"Longitude"},{"name":"Radius"},{"name":"Absolute_VTEC"}],"data":[["2013-11-25T00:00:00Z",50.0,10.0,6800000.0,12.5],["2013-11-25T00:01:00Z",0.0,0.0,0.0,9.0]]}"#;
        let rows = parse_raw(body.as_bytes()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].lat, 50.0);
        assert_eq!(rows[0].lon, 10.0);
        assert_eq!(rows[0].radius_km, 6800.0);
        let expected = days_from_civil(2013, 11, 25).unwrap() as f64 * 86400.0;
        assert_eq!(rows[0].t_unix, expected);
        assert_eq!(rows[0].vtec, 12.5);
    }

    #[test]
    fn hapi_json_object_rows_keep_values() {
        let body = r#"[{"Timestamp":"2013-11-25T00:00:00Z","Latitude":-30.0,"Longitude":200.0,"Radius":6900000.0,"Absolute_VTEC":3.25}]"#;
        let rows = parse_raw(body.as_bytes()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].lat, -30.0);
        assert_eq!(rows[0].lon, 200.0);
        assert_eq!(rows[0].radius_km, 6900.0);
        assert_eq!(rows[0].vtec, 3.25);
    }

    #[test]
    fn foreign_bytes_stay_unread() {
        assert!(parse_raw(b"SCTE").is_none());
        assert!(parse_raw(b"XXXX").is_none());
    }
}
