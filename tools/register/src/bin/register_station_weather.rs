use arrow::array::{
    Array, ArrayRef, Float32Array, Float64Array, Int16Array, Int32Array, Int64Array,
    LargeStringArray, StringArray, TimestampMicrosecondArray, TimestampMillisecondArray,
    TimestampNanosecondArray, TimestampSecondArray, UInt8Array, UInt16Array, UInt32Array,
    UInt64Array,
};
use omegaflow::archivar::civil_date;
use omegaflow::inflate::inflate;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const SCHEMA: &str = "nebra.register.measurement.v1";
const DEFAULT_RADIUS_KM: f64 = 250.0;

struct FieldDef {
    key: &'static str,
    label: &'static str,
    unit: &'static str,
}

const FIELDS: [FieldDef; 13] = [
    FieldDef {
        key: "air_temperature",
        label: "Air temperature",
        unit: "°C",
    },
    FieldDef {
        key: "dew_point",
        label: "Dew point",
        unit: "°C",
    },
    FieldDef {
        key: "relative_humidity",
        label: "Relative humidity",
        unit: "%",
    },
    FieldDef {
        key: "wind_speed",
        label: "Wind",
        unit: "km/h",
    },
    FieldDef {
        key: "wind_gust",
        label: "Wind gust",
        unit: "km/h",
    },
    FieldDef {
        key: "wind_direction",
        label: "Wind direction",
        unit: "°",
    },
    FieldDef {
        key: "pressure",
        label: "Pressure",
        unit: "hPa",
    },
    FieldDef {
        key: "precipitation",
        label: "Precipitation",
        unit: "mm/h",
    },
    FieldDef {
        key: "cloud_cover",
        label: "Cloud cover",
        unit: "%",
    },
    FieldDef {
        key: "visibility",
        label: "Visibility",
        unit: "m",
    },
    FieldDef {
        key: "wave_height",
        label: "Wave height",
        unit: "m",
    },
    FieldDef {
        key: "wave_period",
        label: "Wave period",
        unit: "s",
    },
    FieldDef {
        key: "water_temperature",
        label: "Water temperature",
        unit: "°C",
    },
];

#[derive(Clone, Debug, Default)]
struct RegisterBlock {
    title: String,
    format: String,
    access_urls: Vec<String>,
    license: Option<String>,
    harvest: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct RawValue {
    value: f64,
    raw: String,
    unit: &'static str,
}

#[derive(Clone, Debug)]
struct StationRead {
    id: String,
    name: String,
    lat: f64,
    lon: f64,
    distance_km: f64,
    source_id: &'static str,
    source_label: &'static str,
    attribution: String,
    observed_at: String,
    values: BTreeMap<&'static str, RawValue>,
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn usage() -> &'static str {
    "usage: register_station_weather --lat <deg> --lon <deg> [--radius-km <km>] [--register <path>] [--stations <path>] [--out <path>]\n       register_station_weather --listen <addr> [--radius-km <km>] [--register <path>] [--stations <path>]"
}

fn parse_register(text: &str) -> Vec<RegisterBlock> {
    let mut blocks = Vec::new();
    let mut cur = RegisterBlock::default();
    let mut has_content = false;
    let mut flush = |block: &mut RegisterBlock, has_content: &mut bool| {
        if *has_content {
            blocks.push(std::mem::take(block));
        }
        *has_content = false;
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut cur, &mut has_content);
            continue;
        }
        has_content = true;
        if let Some(rest) = line.strip_prefix("title ") {
            cur.title = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("format ") {
            cur.format = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("accessURL ") {
            cur.access_urls.push(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("license ") {
            cur.license = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("harvest ") {
            cur.harvest.push(rest.trim().to_string());
        }
    }
    flush(&mut cur, &mut has_content);
    blocks
}

fn load_register(path: &str) -> Result<Vec<RegisterBlock>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    Ok(parse_register(&text))
}

#[derive(Clone, Debug)]
struct StationCoord {
    name: String,
    lat: f64,
    lon: f64,
}

fn parse_station_blocks(text: &str) -> HashMap<String, StationCoord> {
    let mut out = HashMap::new();
    let mut station = String::new();
    let mut name = String::new();
    let mut lat: Option<f64> = None;
    let mut lon: Option<f64> = None;
    let mut flush =
        |station: &mut String, name: &mut String, lat: &mut Option<f64>, lon: &mut Option<f64>| {
            if !station.is_empty()
                && let (Some(la), Some(lo)) = (*lat, *lon)
            {
                out.insert(
                    std::mem::take(station),
                    StationCoord {
                        name: std::mem::take(name),
                        lat: la,
                        lon: lo,
                    },
                );
            }
            station.clear();
            name.clear();
            *lat = None;
            *lon = None;
        };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut station, &mut name, &mut lat, &mut lon);
            continue;
        }
        if let Some(rest) = line.strip_prefix("station ") {
            station = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("name ") {
            name = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("lat ") {
            lat = rest.trim().parse::<f64>().ok();
        } else if let Some(rest) = line.strip_prefix("lon ") {
            lon = rest.trim().parse::<f64>().ok();
        }
    }
    flush(&mut station, &mut name, &mut lat, &mut lon);
    out
}

fn distance_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> Option<f64> {
    let inverse =
        omegaflow::archivar::geodesic::Vincenty::wgs84().inverse(lat1, lon1, lat2, lon2)?;
    let km = inverse.distance_m / 1000.0;
    km.is_finite().then_some(km)
}

fn blocked_attribution(block: &RegisterBlock, label: &str) -> String {
    let spdx = block
        .license
        .as_deref()
        .and_then(|l| l.split_whitespace().next())
        .filter(|s| !s.is_empty());
    match spdx {
        Some(license) => format!("{label} · {license}"),
        None => label.to_string(),
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn iso_from_unix(secs: i64) -> Option<String> {
    if secs < 0 {
        return None;
    }
    let unix = secs as u64;
    let sod = unix % 86400;
    let (year, month, day) = civil_date(unix);
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    ))
}

fn iso_now() -> Option<String> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    iso_from_unix(secs)
}

fn json_num(v: &Value, key: &str) -> Option<f64> {
    let x = v.get(key)?;
    x.as_f64()
        .filter(|n| n.is_finite())
        .or_else(|| x.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .filter(|n| n.is_finite())
}

fn json_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}

fn normalize_iso(raw: &str) -> String {
    let s = raw.trim();
    if let Some(base) = s.strip_suffix("+00:00") {
        format!("{base}Z")
    } else {
        s.to_string()
    }
}

fn put_num(
    values: &mut BTreeMap<&'static str, RawValue>,
    field: &'static str,
    value: Option<f64>,
    unit: &'static str,
) {
    if let Some(v) = value.filter(|v| v.is_finite()) {
        values.insert(
            field,
            RawValue {
                value: v,
                raw: Value::from(v).to_string(),
                unit,
            },
        );
    }
}

fn put_token(
    values: &mut BTreeMap<&'static str, RawValue>,
    field: &'static str,
    token: Option<&str>,
    unit: &'static str,
) {
    if let Some(v) = token.and_then(|t| raw_value(t, unit)) {
        values.insert(field, v);
    }
}

fn raw_value(token: &str, unit: &'static str) -> Option<RawValue> {
    let raw = token.trim();
    if raw.is_empty() || raw == "MM" || raw == "-999" || raw == "999999" {
        return None;
    }
    let value = raw.parse::<f64>().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some(RawValue {
        value,
        raw: raw.to_string(),
        unit,
    })
}

fn http_get_bytes_timeout(url: &str, seconds: u64) -> Option<Vec<u8>> {
    let headers = [(
        "User-Agent".to_string(),
        "omegaflow-station-weather/1.0".to_string(),
    )];
    omegaflow::archivar::fetch_raw_bytes_headers_with(
        url,
        &headers,
        omegaflow::archivar::RetryPolicy::Transient,
        seconds,
    )
}

fn http_get_bytes(url: &str) -> Option<Vec<u8>> {
    http_get_bytes_timeout(url, 3)
}

fn fresh_iso(raw: &str, max_hours: i64) -> bool {
    let s = raw.trim();
    if s.len() < 19 {
        return false;
    }
    let year = s.get(0..4).and_then(|x| x.parse::<i64>().ok());
    let month = s.get(5..7).and_then(|x| x.parse::<i64>().ok());
    let day = s.get(8..10).and_then(|x| x.parse::<i64>().ok());
    let hour = s.get(11..13).and_then(|x| x.parse::<i64>().ok());
    let minute = s.get(14..16).and_then(|x| x.parse::<i64>().ok());
    let second = s.get(17..19).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(h), Some(mi), Some(sec)) =
        (year, month, day, hour, minute, second)
    else {
        return false;
    };
    let Some(days) = omegaflow::lsk::days_from_civil(y, m, d) else {
        return false;
    };
    let stamp = days * 86400 + h * 3600 + mi * 60 + sec;
    let now = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => return false,
    };
    let age = now - stamp;
    (-3600..=max_hours * 3600).contains(&age)
}

fn fetch_brightsky(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    if !(47.0..=55.5).contains(&lat) || !(5.5..=15.5).contains(&lon) {
        return Vec::new();
    }
    let url = format!("https://api.brightsky.dev/current_weather?lat={lat}&lon={lon}");
    let Some(bytes) = http_get_bytes(&url) else {
        eprintln!("brightsky: fetch void");
        return Vec::new();
    };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    let Some(w) = v.get("weather") else {
        return Vec::new();
    };
    let source_id = json_num(w, "source_id");
    let sources = v.get("sources").and_then(Value::as_array);
    let st = sources.and_then(|arr| {
        arr.iter().find(|s| {
            json_num(s, "id")
                .zip(source_id)
                .is_some_and(|(a, b)| a == b)
        })
    });
    let st = match st {
        Some(value) => Some(value),
        None => sources.and_then(|arr| arr.first()),
    };
    let mut slat = match st.and_then(|s| json_num(s, "lat")) {
        Some(value) if value.is_finite() => value,
        _ => lat,
    };
    let mut slon = match st.and_then(|s| json_num(s, "lon")) {
        Some(value) if value.is_finite() => value,
        _ => lon,
    };
    if !slat.is_finite() {
        slat = lat;
    }
    if !slon.is_finite() {
        slon = lon;
    }
    let Some(dist_km) = distance_km(lat, lon, slat, slon) else {
        return Vec::new();
    };
    if dist_km > radius_km {
        return Vec::new();
    }
    let station_id = st
        .and_then(|s| json_str(s, "dwd_station_id"))
        .map(|s| s.to_string())
        .or_else(|| source_id.map(|id| format!("{id}")));
    let station_id = match station_id {
        Some(id) => id,
        None => return Vec::new(),
    };
    let name = match st.and_then(|s| json_str(s, "station_name")) {
        Some(value) => value,
        None => "DWD station",
    };
    let observed_at = w
        .get("timestamp")
        .and_then(Value::as_str)
        .map(normalize_iso);
    let Some(observed_at) = observed_at else {
        return Vec::new();
    };
    if !fresh_iso(&observed_at, 6) {
        return Vec::new();
    }
    let mut values = BTreeMap::new();
    put_num(
        &mut values,
        "air_temperature",
        json_num(w, "temperature"),
        "°C",
    );
    put_num(&mut values, "dew_point", json_num(w, "dew_point"), "°C");
    put_num(
        &mut values,
        "relative_humidity",
        json_num(w, "relative_humidity"),
        "%",
    );
    put_num(
        &mut values,
        "wind_speed",
        json_num(w, "wind_speed_10"),
        "m/s",
    );
    put_num(
        &mut values,
        "wind_gust",
        json_num(w, "wind_gust_speed_10"),
        "m/s",
    );
    put_num(
        &mut values,
        "wind_direction",
        json_num(w, "wind_direction_10"),
        "°",
    );
    put_num(&mut values, "pressure", json_num(w, "pressure_msl"), "hPa");
    put_num(
        &mut values,
        "precipitation",
        json_num(w, "precipitation_60"),
        "mm",
    );
    put_num(&mut values, "cloud_cover", json_num(w, "cloud_cover"), "%");
    put_num(&mut values, "visibility", json_num(w, "visibility"), "m");
    vec![StationRead {
        id: format!("brightsky:dwd:{station_id}"),
        name: name.to_string(),
        lat: slat,
        lon: slon,
        distance_km: dist_km,
        source_id: "brightsky_dwd",
        source_label: "DWD Bright Sky",
        attribution: "Deutscher Wetterdienst (DWD) · CC-BY-4.0".to_string(),
        observed_at,
        values,
    }]
}

fn fetch_sensor_community(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let dlat = 0.7_f64;
    let dlon = (dlat / lat.to_radians().cos().abs().max(0.25)).min(4.0);
    let bbox = format!(
        "{:.4},{:.4},{:.4},{:.4}",
        lat - dlat,
        lon - dlon,
        lat + dlat,
        lon + dlon
    );
    let url = format!("https://data.sensor.community/airrohr/v1/filter/box={bbox}");
    let Some(bytes) = http_get_bytes(&url) else {
        eprintln!("sensor.community: fetch void");
        return Vec::new();
    };
    let Ok(root) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    let Some(rows) = root.as_array() else {
        return Vec::new();
    };
    let max_dist = radius_km.min(100.0);
    let mut by_loc: HashMap<String, StationRead> = HashMap::new();
    for row in rows {
        let Some(loc) = row.get("location") else {
            continue;
        };
        if json_num(loc, "indoor") == Some(1.0) {
            continue;
        }
        let Some(id) = loc
            .get("id")
            .and_then(|x| x.as_str().map(|s| s.to_string()))
            .or_else(|| {
                loc.get("id")
                    .and_then(|x| x.as_i64())
                    .map(|n| n.to_string())
            })
        else {
            continue;
        };
        let Some(slat) = json_num(loc, "latitude") else {
            continue;
        };
        let Some(slon) = json_num(loc, "longitude") else {
            continue;
        };
        let Some(dist) = distance_km(lat, lon, slat, slon) else {
            continue;
        };
        if dist > max_dist {
            continue;
        }
        let mut temp = None;
        let mut hum = None;
        let mut pressure = None;
        let mut pressure_sealevel = None;
        if let Some(vals) = row.get("sensordatavalues").and_then(Value::as_array) {
            for sv in vals {
                let Some(kind) = json_str(sv, "value_type") else {
                    continue;
                };
                let Some(raw) = json_str(sv, "value") else {
                    continue;
                };
                match kind {
                    "temperature" => temp = Some(raw),
                    "humidity" => hum = Some(raw),
                    "pressure" => pressure = Some(raw),
                    "pressure_at_sealevel" => pressure_sealevel = Some(raw),
                    _ => {}
                }
            }
        }
        if temp.is_none() && hum.is_none() && pressure.is_none() && pressure_sealevel.is_none() {
            continue;
        }
        let observed_at =
            json_str(row, "timestamp").map(|s| format!("{}Z", s.trim().replace(' ', "T")));
        let Some(observed_at) = observed_at else {
            continue;
        };
        if !fresh_iso(&observed_at, 6) {
            continue;
        }
        let mut values = BTreeMap::new();
        put_token(&mut values, "air_temperature", temp, "°C");
        put_token(&mut values, "relative_humidity", hum, "%");
        let chosen_pressure = match pressure_sealevel {
            Some(v) => Some(v),
            None => pressure,
        };
        put_token(&mut values, "pressure", chosen_pressure, "Pa");
        let station = StationRead {
            id: format!("sc:{id}"),
            name: format!("Citizen station #{id}"),
            lat: slat,
            lon: slon,
            distance_km: dist,
            source_id: "sensor_community",
            source_label: "Sensor.Community",
            attribution: "Sensor.Community contributors".to_string(),
            observed_at,
            values,
        };
        by_loc
            .entry(id)
            .and_modify(|old| {
                if dist < old.distance_km {
                    *old = StationRead {
                        id: station.id.clone(),
                        name: station.name.clone(),
                        lat: station.lat,
                        lon: station.lon,
                        distance_km: station.distance_km,
                        source_id: station.source_id,
                        source_label: station.source_label,
                        attribution: station.attribution.clone(),
                        observed_at: station.observed_at.clone(),
                        values: station.values.clone(),
                    };
                }
            })
            .or_insert(station);
    }
    let mut out: Vec<StationRead> = by_loc.into_values().collect();
    out.sort_by(|a, b| a.distance_km.total_cmp(&b.distance_km));
    out.truncate(4);
    out
}

fn fetch_opensensemap(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let dlat = 0.35_f64;
    let dlon = (dlat / lat.to_radians().cos().abs().max(0.25)).min(2.0);
    let bbox = format!(
        "{:.4},{:.4},{:.4},{:.4}",
        lon - dlon,
        lat - dlat,
        lon + dlon,
        lat + dlat
    );
    let url = format!("https://api.opensensemap.org/boxes?bbox={bbox}");
    let Some(bytes) = http_get_bytes(&url) else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_slice::<Value>(&bytes) else {
        return Vec::new();
    };
    let Some(rows) = root.as_array() else {
        return Vec::new();
    };
    let max_dist = radius_km.min(100.0);
    let mut near: Vec<(f64, String, String, f64, f64)> = Vec::new();
    for row in rows {
        if json_str(row, "exposure") != Some("outdoor") {
            continue;
        }
        let Some(id) = json_str(row, "_id").or_else(|| json_str(row, "id")) else {
            continue;
        };
        let Some(slat) = json_num(row, "latitude") else {
            continue;
        };
        let Some(slon) = json_num(row, "longitude") else {
            continue;
        };
        let Some(dist) = distance_km(lat, lon, slat, slon) else {
            continue;
        };
        if dist > max_dist {
            continue;
        }
        let name = match json_str(row, "name") {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => "openSenseMap station".to_string(),
        };
        near.push((dist, id.to_string(), name, slat, slon));
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(3);
    let mut out = Vec::new();
    for (dist, id, name, slat, slon) in near {
        let detail_url = format!("https://api.opensensemap.org/boxes/{id}");
        let Some(detail_bytes) = http_get_bytes(&detail_url) else {
            continue;
        };
        let Ok(detail) = serde_json::from_slice::<Value>(&detail_bytes) else {
            continue;
        };
        let Some(sensors) = detail.get("sensors").and_then(Value::as_array) else {
            continue;
        };
        let mut values = BTreeMap::new();
        let mut observed_at = String::new();
        for sensor in sensors {
            let title = match json_str(sensor, "title") {
                Some(value) => value.to_lowercase(),
                None => String::new(),
            };
            let unit = match json_str(sensor, "unit") {
                Some(value) => value,
                None => "",
            };
            let Some(last) = sensor.get("lastMeasurement") else {
                continue;
            };
            let Some(raw) = json_str(last, "value") else {
                continue;
            };
            let Some(value) = raw.trim().parse::<f64>().ok() else {
                continue;
            };
            if !value.is_finite() {
                continue;
            }
            let created = match json_str(last, "createdAt") {
                Some(value) => value.to_string(),
                None => String::new(),
            };
            if created > observed_at {
                observed_at = created;
            }
            if title.contains("temperature") || unit == "°C" || unit == "C" {
                values.insert(
                    "air_temperature",
                    RawValue {
                        value,
                        raw: raw.trim().to_string(),
                        unit: "°C",
                    },
                );
            } else if title.contains("humidity") || unit == "%" {
                values.insert(
                    "relative_humidity",
                    RawValue {
                        value,
                        raw: raw.trim().to_string(),
                        unit: "%",
                    },
                );
            } else if title.contains("pressure") || unit.eq_ignore_ascii_case("hpa") {
                let unit_label = match json_str(sensor, "unit") {
                    Some("Pa") => "Pa",
                    _ => "hPa",
                };
                values.insert(
                    "pressure",
                    RawValue {
                        value,
                        raw: raw.trim().to_string(),
                        unit: unit_label,
                    },
                );
            }
        }
        if values.is_empty() || observed_at.is_empty() {
            continue;
        }
        let observed_at = normalize_iso(&observed_at);
        if !fresh_iso(&observed_at, 6) {
            continue;
        }
        out.push(StationRead {
            id: format!("osm:{id}"),
            name,
            lat: slat,
            lon: slon,
            distance_km: dist,
            source_id: "opensensemap",
            source_label: "openSenseMap",
            attribution: "openSenseMap contributors".to_string(),
            observed_at,
            values,
        });
    }
    out
}

fn fetch_metar_bbox(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let dlat = 1.5_f64;
    let dlon = (dlat / lat.to_radians().cos().abs().max(0.25)).min(8.0);
    let bbox = format!(
        "{:.4},{:.4},{:.4},{:.4}",
        lat - dlat,
        lon - dlon,
        lat + dlat,
        lon + dlon
    );
    let url = format!("https://aviationweather.gov/api/data/metar?bbox={bbox}&format=json");
    let Some(bytes) = http_get_bytes(&url) else {
        eprintln!("aviationweather_metar: fetch void");
        return Vec::new();
    };
    let block = RegisterBlock {
        license: Some("LicenseRef-PD-USGov https://aviationweather.gov/".to_string()),
        ..RegisterBlock::default()
    };
    parse_metar_json(&bytes, &block, lat, lon, radius_km.min(250.0))
}

struct NdbcActive {
    id: String,
    name: String,
    lat: f64,
    lon: f64,
}

fn xml_attr(segment: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = segment.find(&needle)? + needle.len();
    let rest = &segment[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn ndbc_active_catalog() -> &'static [NdbcActive] {
    static CAT: OnceLock<Vec<NdbcActive>> = OnceLock::new();
    CAT.get_or_init(|| {
        let Some(bytes) = http_get_bytes("https://www.ndbc.noaa.gov/activestations.xml") else {
            eprintln!("ndbc: active station fetch void");
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut out = Vec::new();
        for chunk in text.split("<station ").skip(1) {
            let seg = match chunk.split("/>").next() {
                Some(value) => value,
                None => chunk,
            };
            let (Some(id), Some(lat), Some(lon)) = (
                xml_attr(seg, "id"),
                xml_attr(seg, "lat").and_then(|s| s.parse::<f64>().ok()),
                xml_attr(seg, "lon").and_then(|s| s.parse::<f64>().ok()),
            ) else {
                continue;
            };
            let name = match xml_attr(seg, "name") {
                Some(value) => value,
                None => String::new(),
            };
            out.push(NdbcActive { id, name, lat, lon });
        }
        out
    })
    .as_slice()
}

fn fetch_ndbc_active(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let max_dist = radius_km.min(150.0);
    let mut near: Vec<(f64, &NdbcActive)> = ndbc_active_catalog()
        .iter()
        .filter_map(|st| {
            let dist = distance_km(lat, lon, st.lat, st.lon)?;
            (dist <= max_dist).then_some((dist, st))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(3);
    if near.is_empty() {
        return Vec::new();
    }
    let block = RegisterBlock {
        license: Some("LicenseRef-PD-USGov https://www.ndbc.noaa.gov/".to_string()),
        ..RegisterBlock::default()
    };
    let mut out = Vec::new();
    for (dist, st) in near {
        let url = format!("https://www.ndbc.noaa.gov/data/realtime2/{}.txt", st.id);
        let Some(bytes) = http_get_bytes(&url) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            continue;
        };
        let coord = StationCoord {
            name: st.name.clone(),
            lat: st.lat,
            lon: st.lon,
        };
        let key = format!("ndbc:{}", st.id);
        if let Some(mut station) = parse_ndbc_text(text, &key, &coord, &block, lat, lon) {
            station.distance_km = dist;
            if fresh_iso(&station.observed_at, 6) {
                out.push(station);
            }
        }
    }
    out
}

fn zip_text_matching<F: Fn(&str) -> bool>(data: &[u8], matches: F) -> Option<String> {
    let mut i = 0usize;
    while i + 30 <= data.len() {
        if data.get(i..i + 4)? != b"PK\x03\x04" {
            break;
        }
        let flags = u16::from_le_bytes([data[i + 6], data[i + 7]]);
        let method = u16::from_le_bytes([data[i + 8], data[i + 9]]);
        let compressed =
            u32::from_le_bytes([data[i + 18], data[i + 19], data[i + 20], data[i + 21]]) as usize;
        let name_len = u16::from_le_bytes([data[i + 26], data[i + 27]]) as usize;
        let extra_len = u16::from_le_bytes([data[i + 28], data[i + 29]]) as usize;
        let name_start = i + 30;
        let name_end = name_start.checked_add(name_len)?;
        let name = std::str::from_utf8(data.get(name_start..name_end)?).ok()?;
        let start = name_end.checked_add(extra_len)?;
        let end = start.checked_add(compressed)?;
        let payload = data.get(start..end)?;
        if matches(name) {
            if flags & 0x0008 != 0 {
                return None;
            }
            let body = match method {
                0 => payload.to_vec(),
                8 => inflate(payload)?,
                _ => return None,
            };
            return Some(latin1(&body));
        }
        i = end;
    }
    None
}

struct Dwd10Station {
    id: String,
    name: String,
    lat: f64,
    lon: f64,
    has_temp: bool,
    has_precip: bool,
    has_wind: bool,
}

fn dwd10_catalog() -> &'static [Dwd10Station] {
    static CAT: OnceLock<Vec<Dwd10Station>> = OnceLock::new();
    CAT.get_or_init(|| {
        let products = [
            (
                "temp",
                "https://opendata.dwd.de/climate_environment/CDC/help/zehn_now_tu_Beschreibung_Stationen.txt",
            ),
            (
                "precip",
                "https://opendata.dwd.de/climate_environment/CDC/help/zehn_now_rr_Beschreibung_Stationen.txt",
            ),
            (
                "wind",
                "https://opendata.dwd.de/climate_environment/CDC/help/zehn_now_ff_Beschreibung_Stationen.txt",
            ),
        ];
        let mut merged: HashMap<String, Dwd10Station> = HashMap::new();
        for (kind, url) in products {
            let Some(bytes) = http_get_bytes(url) else {
                continue;
            };
            let text = latin1(&bytes);
            for line in text.lines() {
                let toks: Vec<&str> = line.split_whitespace().collect();
                if toks.len() < 9 {
                    continue;
                }
                let id = toks[0];
                if id.len() < 4 || !id.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let (Some(lat), Some(lon)) = (
                    toks[4].replace(',', ".").parse::<f64>().ok(),
                    toks[5].replace(',', ".").parse::<f64>().ok(),
                ) else {
                    continue;
                };
                if !lat.is_finite()
                    || !lon.is_finite()
                    || !(-90.0..=90.0).contains(&lat)
                    || !(-180.0..=180.0).contains(&lon)
                {
                    continue;
                }
                let name = toks[6..toks.len() - 2].join(" ");
                if name.is_empty() {
                    continue;
                }
                let entry = merged
                    .entry(id.to_string())
                    .or_insert_with(|| Dwd10Station {
                        id: id.to_string(),
                        name: name.clone(),
                        lat,
                        lon,
                        has_temp: false,
                        has_precip: false,
                        has_wind: false,
                    });
                match kind {
                    "temp" => entry.has_temp = true,
                    "precip" => entry.has_precip = true,
                    "wind" => entry.has_wind = true,
                    _ => {}
                }
            }
        }
        let mut out: Vec<Dwd10Station> = merged.into_values().collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    })
    .as_slice()
}

fn parse_dwd_now_row(text: &str) -> Option<(String, HashMap<String, String>)> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let head_line = lines.next()?;
    let head: Vec<String> = head_line
        .trim_start_matches('\u{feff}')
        .split(';')
        .map(|s| s.trim().to_string())
        .collect();
    let i_ts = head.iter().position(|c| c == "MESS_DATUM")?;
    let mut best_ts = String::new();
    let mut best_vals: HashMap<String, String> = HashMap::new();
    for line in lines {
        let parts: Vec<&str> = line.split(';').collect();
        let Some(raw_ts) = parts.get(i_ts) else {
            continue;
        };
        let ts = raw_ts.trim();
        if ts.len() < 12 || !ts.as_bytes()[..12].iter().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if ts[..12] > *best_ts {
            best_ts = ts[..12].to_string();
            best_vals.clear();
            for (idx, name) in head.iter().enumerate() {
                if matches!(
                    name.as_str(),
                    "STATIONS_ID" | "MESS_DATUM" | "QN" | "eor" | ""
                ) {
                    continue;
                }
                if let Some(raw) = parts.get(idx) {
                    let token = raw.trim();
                    if !token.is_empty() && token != "-999" {
                        best_vals.insert(name.clone(), token.to_string());
                    }
                }
            }
        }
    }
    if best_ts.is_empty() {
        None
    } else {
        Some((best_ts, best_vals))
    }
}

fn dwd_ts_iso(ts: &str) -> Option<String> {
    if ts.len() < 12 {
        return None;
    }
    Some(format!(
        "{}-{}-{}T{}:{}:00Z",
        &ts[0..4],
        &ts[4..6],
        &ts[6..8],
        &ts[8..10],
        &ts[10..12]
    ))
}

fn fetch_dwd_cdc(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let cat = dwd10_catalog();
    let max_dist = radius_km.min(200.0);
    let mut selected: Vec<(f64, &Dwd10Station)> = Vec::new();
    let mut seen = HashSet::new();
    for kind in ["temp", "precip", "wind"] {
        let limit = if kind == "wind" { 2 } else { 3 };
        let mut group: Vec<(f64, &Dwd10Station)> = cat
            .iter()
            .filter(|st| match kind {
                "temp" => st.has_temp,
                "precip" => st.has_precip,
                _ => st.has_wind,
            })
            .filter_map(|st| {
                let dist = distance_km(lat, lon, st.lat, st.lon)?;
                (dist <= max_dist).then_some((dist, st))
            })
            .collect();
        group.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (dist, st) in group.into_iter().take(limit) {
            if selected.len() >= 8 {
                break;
            }
            if seen.insert(st.id.clone()) {
                selected.push((dist, st));
            }
        }
    }
    let base =
        "https://opendata.dwd.de/climate_environment/CDC/observations_germany/climate/10_minutes";
    let mut jobs: Vec<(usize, &'static str, String)> = Vec::new();
    for (idx, (_, st)) in selected.iter().enumerate() {
        if st.has_temp {
            jobs.push((
                idx,
                "temp",
                format!(
                    "{base}/air_temperature/now/10minutenwerte_TU_{}_now.zip",
                    st.id
                ),
            ));
        }
        if st.has_precip {
            jobs.push((
                idx,
                "precip",
                format!(
                    "{base}/precipitation/now/10minutenwerte_nieder_{}_now.zip",
                    st.id
                ),
            ));
        }
        if st.has_wind {
            jobs.push((
                idx,
                "wind",
                format!("{base}/wind/now/10minutenwerte_wind_{}_now.zip", st.id),
            ));
        }
    }
    let results: Vec<(
        usize,
        &'static str,
        Option<(String, HashMap<String, String>)>,
    )> = std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .into_iter()
            .map(|(idx, kind, url)| {
                scope.spawn(move || {
                    let fetched = http_get_bytes_timeout(&url, 5)
                        .and_then(|bytes| zip_text_matching(&bytes, |n| n.contains("produkt")))
                        .and_then(|text| parse_dwd_now_row(&text));
                    (idx, kind, fetched)
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .collect()
    });
    let mut out = Vec::new();
    for (idx, (dist, st)) in selected.iter().enumerate() {
        let mut values = BTreeMap::new();
        let mut latest_ts = String::new();
        for (_, kind, fetched) in results.iter().filter(|(job_idx, _, _)| *job_idx == idx) {
            let Some((ts, vals)) = fetched else {
                continue;
            };
            if *ts > latest_ts {
                latest_ts = ts.clone();
            }
            match *kind {
                "temp" => {
                    put_token(
                        &mut values,
                        "air_temperature",
                        vals.get("TT_10").map(String::as_str),
                        "°C",
                    );
                    put_token(
                        &mut values,
                        "pressure",
                        vals.get("PP_10").map(String::as_str),
                        "hPa",
                    );
                    put_token(
                        &mut values,
                        "relative_humidity",
                        vals.get("RF_10").map(String::as_str),
                        "%",
                    );
                    put_token(
                        &mut values,
                        "dew_point",
                        vals.get("TD_10").map(String::as_str),
                        "°C",
                    );
                }
                "precip" => {
                    put_token(
                        &mut values,
                        "precipitation",
                        vals.get("RWS_10").map(String::as_str),
                        "mm",
                    );
                }
                "wind" => {
                    put_token(
                        &mut values,
                        "wind_speed",
                        vals.get("FF_10").map(String::as_str),
                        "m/s",
                    );
                    put_token(
                        &mut values,
                        "wind_direction",
                        vals.get("DD_10").map(String::as_str),
                        "°",
                    );
                }
                _ => {}
            }
        }
        let Some(observed_at) = dwd_ts_iso(&latest_ts) else {
            continue;
        };
        if values.is_empty() || !fresh_iso(&observed_at, 3) {
            continue;
        }
        out.push(StationRead {
            id: format!("dwd:{}", st.id),
            name: st.name.clone(),
            lat: st.lat,
            lon: st.lon,
            distance_km: *dist,
            source_id: "dwd_cdc",
            source_label: "DWD CDC 10 min",
            attribution: "Deutscher Wetterdienst (DWD CDC) · CC-BY-4.0".to_string(),
            observed_at,
            values,
        });
    }
    out
}

struct SwissStation {
    abbr: String,
    name: String,
    lat: f64,
    lon: f64,
}

fn swiss_catalog() -> &'static [SwissStation] {
    static CAT: OnceLock<Vec<SwissStation>> = OnceLock::new();
    CAT.get_or_init(|| {
        let Some(bytes) = http_get_bytes(
            "https://data.geo.admin.ch/ch.meteoschweiz.ogd-smn/ogd-smn_meta_stations.csv",
        ) else {
            return Vec::new();
        };
        let text = latin1(&bytes);
        let mut rows = text.lines().filter(|l| !l.trim().is_empty());
        let Some(head) = rows.next() else {
            return Vec::new();
        };
        let head: Vec<String> = head
            .split(';')
            .map(|c| c.trim().trim_matches('"').to_string())
            .collect();
        let col = |name: &str| head.iter().position(|c| c == name);
        let (Some(i_abbr), Some(i_name), Some(i_lat), Some(i_lon)) = (
            col("station_abbr"),
            col("station_name"),
            col("station_coordinates_wgs84_lat"),
            col("station_coordinates_wgs84_lon"),
        ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for row in rows {
            let cols: Vec<&str> = row.split(';').collect();
            let Some(abbr) = cols.get(i_abbr) else {
                continue;
            };
            let Some(name) = cols.get(i_name) else {
                continue;
            };
            let (Some(lat), Some(lon)) = (
                cols.get(i_lat).and_then(|s| s.parse::<f64>().ok()),
                cols.get(i_lon).and_then(|s| s.parse::<f64>().ok()),
            ) else {
                continue;
            };
            out.push(SwissStation {
                abbr: abbr.trim().trim_matches('"').to_string(),
                name: name.trim().trim_matches('"').to_string(),
                lat,
                lon,
            });
        }
        out
    })
    .as_slice()
}

fn iso_from_dmy_hm(raw: &str) -> Option<String> {
    let s = raw.trim();
    let date_time: Vec<&str> = s.split_whitespace().collect();
    if date_time.len() < 2 {
        return None;
    }
    let date: Vec<&str> = date_time[0].split('.').collect();
    let time: Vec<&str> = date_time[1].split(':').collect();
    if date.len() < 3 || time.len() < 2 {
        return None;
    }
    let day: i64 = date[0].parse().ok()?;
    let month: i64 = date[1].parse().ok()?;
    let year: i64 = date[2].parse().ok()?;
    let hour: i64 = time[0].parse().ok()?;
    let minute: i64 = time[1].parse().ok()?;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z"
    ))
}

fn fetch_meteoswiss(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    if !(45.7..=47.95).contains(&lat) || !(5.8..=10.7).contains(&lon) {
        return Vec::new();
    }
    let max_dist = radius_km.min(120.0);
    let mut near: Vec<(f64, &SwissStation)> = swiss_catalog()
        .iter()
        .filter_map(|st| {
            let dist = distance_km(lat, lon, st.lat, st.lon)?;
            (dist <= max_dist).then_some((dist, st))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(4);
    let mut out = Vec::new();
    for (dist, st) in near {
        let abbr = st.abbr.to_lowercase();
        let url = format!(
            "https://data.geo.admin.ch/ch.meteoschweiz.ogd-smn/{abbr}/ogd-smn_{abbr}_t_now.csv"
        );
        let Some(bytes) = http_get_bytes(&url) else {
            continue;
        };
        let text = latin1(&bytes);
        let mut rows = text.lines().filter(|l| !l.trim().is_empty());
        let Some(head) = rows.next() else {
            continue;
        };
        let head: Vec<String> = head
            .split(';')
            .map(|c| c.trim().trim_matches('"').to_string())
            .collect();
        let Some(row) = rows.last() else {
            continue;
        };
        let cols: Vec<&str> = row.split(';').collect();
        let col = |name: &str| head.iter().position(|c| c == name);
        let get = |name: &str| -> Option<&str> {
            let idx = col(name)?;
            cols.get(idx).map(|s| s.trim().trim_matches('"'))
        };
        let Some(observed_at) = get("reference_timestamp").and_then(iso_from_dmy_hm) else {
            continue;
        };
        if !fresh_iso(&observed_at, 6) {
            continue;
        }
        let mut values = BTreeMap::new();
        put_token(&mut values, "air_temperature", get("tre200s0"), "°C");
        put_token(&mut values, "relative_humidity", get("ure200s0"), "%");
        put_token(&mut values, "dew_point", get("tde200s0"), "°C");
        put_token(&mut values, "wind_speed", get("fkl010z0"), "m/s");
        put_token(&mut values, "wind_gust", get("fkl010z1"), "m/s");
        put_token(&mut values, "wind_direction", get("dkl010z0"), "°");
        put_token(&mut values, "pressure", get("pp0qnhs0"), "hPa");
        put_token(&mut values, "precipitation", get("rre150z0"), "mm");
        if values.is_empty() {
            continue;
        }
        out.push(StationRead {
            id: format!("meteoswiss:{}", st.abbr),
            name: st.name.clone(),
            lat: st.lat,
            lon: st.lon,
            distance_km: dist,
            source_id: "meteoswiss",
            source_label: "MeteoSwiss (SwissMetNet)",
            attribution: "MeteoSwiss Open Data · attribution".to_string(),
            observed_at,
            values,
        });
    }
    out
}

struct CoopsStation {
    id: String,
    name: String,
    lat: f64,
    lon: f64,
}

fn coops_catalog() -> &'static [CoopsStation] {
    static CAT: OnceLock<Vec<CoopsStation>> = OnceLock::new();
    CAT.get_or_init(|| {
        let Some(bytes) = http_get_bytes(
            "https://api.tidesandcurrents.noaa.gov/mdapi/prod/webapi/stations.json?type=met",
        ) else {
            return Vec::new();
        };
        let Ok(root) = serde_json::from_slice::<Value>(&bytes) else {
            return Vec::new();
        };
        let Some(rows) = root.get("stations").and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for row in rows {
            let (Some(id), Some(name), Some(lat), Some(lon)) = (
                json_str(row, "id"),
                json_str(row, "name"),
                json_num(row, "lat"),
                json_num(row, "lng"),
            ) else {
                continue;
            };
            out.push(CoopsStation {
                id: id.to_string(),
                name: name.to_string(),
                lat,
                lon,
            });
        }
        out
    })
    .as_slice()
}

fn coops_row(station: &str, product: &str) -> Option<(String, Value)> {
    let url = format!(
        "https://api.tidesandcurrents.noaa.gov/api/prod/datagetter?date=latest&station={station}&product={product}&units=metric&time_zone=gmt&application=omegaflow&format=json"
    );
    let bytes = http_get_bytes(&url)?;
    let root = serde_json::from_slice::<Value>(&bytes).ok()?;
    let row = root.get("data")?.as_array()?.first()?.clone();
    let time = match json_str(&row, "t") {
        Some(value) => value.to_string(),
        None => String::new(),
    };
    Some((time, row))
}

fn coops_time_iso(raw: &str) -> Option<String> {
    let s = raw.trim();
    let (date, time) = s.split_once(' ')?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let mut hm = time.split(':');
    let hour: i64 = hm.next()?.parse().ok()?;
    let minute: i64 = hm.next()?.parse().ok()?;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z"
    ))
}

fn json_token(v: &Value, key: &str) -> Option<String> {
    let x = v.get(key)?;
    if let Some(s) = x.as_str() {
        Some(s.trim().to_string())
    } else if x.is_number() {
        Some(x.to_string())
    } else {
        None
    }
}

fn fetch_coops(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let max_dist = radius_km.min(100.0);
    let Some((dist, st)) = coops_catalog()
        .iter()
        .filter_map(|st| {
            let dist = distance_km(lat, lon, st.lat, st.lon)?;
            (dist <= max_dist).then_some((dist, st))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
    else {
        return Vec::new();
    };
    let mut values = BTreeMap::new();
    let mut observed_at = String::new();
    let mut latest = String::new();
    let products = [
        "wind",
        "air_temperature",
        "water_temperature",
        "air_pressure",
        "humidity",
        "visibility",
    ];
    for product in products {
        let Some((time, row)) = coops_row(&st.id, product) else {
            continue;
        };
        if time > latest {
            latest = time;
        }
        match product {
            "wind" => {
                put_token(
                    &mut values,
                    "wind_speed",
                    json_token(&row, "s").as_deref(),
                    "m/s",
                );
                put_token(
                    &mut values,
                    "wind_gust",
                    json_token(&row, "g").as_deref(),
                    "m/s",
                );
                put_token(
                    &mut values,
                    "wind_direction",
                    json_token(&row, "d").as_deref(),
                    "°",
                );
            }
            "air_temperature" => {
                put_token(
                    &mut values,
                    "air_temperature",
                    json_token(&row, "v").as_deref(),
                    "°C",
                );
            }
            "water_temperature" => {
                put_token(
                    &mut values,
                    "water_temperature",
                    json_token(&row, "v").as_deref(),
                    "°C",
                );
            }
            "air_pressure" => {
                put_token(
                    &mut values,
                    "pressure",
                    json_token(&row, "v").as_deref(),
                    "hPa",
                );
            }
            "humidity" => {
                put_token(
                    &mut values,
                    "relative_humidity",
                    json_token(&row, "v").as_deref(),
                    "%",
                );
            }
            "visibility" => {
                put_token(
                    &mut values,
                    "visibility",
                    json_token(&row, "v").as_deref(),
                    "nmi",
                );
            }
            _ => {}
        }
    }
    if !latest.is_empty()
        && let Some(t) = coops_time_iso(&latest)
    {
        observed_at = t;
    }
    if values.is_empty() || observed_at.is_empty() || !fresh_iso(&observed_at, 6) {
        return Vec::new();
    }
    vec![StationRead {
        id: format!("coops:{}", st.id),
        name: format!("{} ({})", st.name, st.id),
        lat: st.lat,
        lon: st.lon,
        distance_km: dist,
        source_id: "noaa_coops",
        source_label: "NOAA CO-OPS",
        attribution: "NOAA CO-OPS · public domain".to_string(),
        observed_at,
        values,
    }]
}

struct SynopStation {
    wmo: String,
    name: String,
    lat: f64,
    lon: f64,
}

fn csv_fields_simple(line: &str) -> Vec<String> {
    line.split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .collect()
}

fn synop_catalog() -> &'static [SynopStation] {
    static CAT: OnceLock<Vec<SynopStation>> = OnceLock::new();
    CAT.get_or_init(|| {
        let Some(bytes) = http_get_bytes("https://www.ncei.noaa.gov/pub/data/noaa/isd-history.csv")
        else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        let now_year = match iso_now().and_then(|s| s.get(0..4).and_then(|y| y.parse::<i64>().ok()))
        {
            Some(year) => year,
            None => return Vec::new(),
        };
        let min_end = format!("{:04}0101", now_year - 5);
        let mut best: HashMap<String, (String, SynopStation)> = HashMap::new();
        for line in text.lines().skip(1) {
            if line.trim().is_empty() {
                continue;
            }
            let f = csv_fields_simple(line);
            if f.len() < 11 {
                continue;
            }
            let usaf = f[0].trim();
            if usaf.len() != 6 || !usaf.bytes().all(|b| b.is_ascii_digit()) || !usaf.ends_with('0')
            {
                continue;
            }
            let wmo = &usaf[..5];
            if wmo == "99999" {
                continue;
            }
            let end = f[10].trim();
            if end.len() < 8 || end < min_end.as_str() {
                continue;
            }
            let (Ok(lat), Ok(lon)) = (f[6].trim().parse::<f64>(), f[7].trim().parse::<f64>())
            else {
                continue;
            };
            if !(-90.0..=90.0).contains(&lat)
                || !(-180.0..=180.0).contains(&lon)
                || (lat == 0.0 && lon == 0.0)
            {
                continue;
            }
            let name = f[2].trim().to_string();
            let st = SynopStation {
                wmo: wmo.to_string(),
                name,
                lat,
                lon,
            };
            let replace = match best.get(wmo) {
                None => true,
                Some((old_end, _)) => end > old_end.as_str(),
            };
            if replace {
                best.insert(wmo.to_string(), (end.to_string(), st));
            }
        }
        let mut out: Vec<SynopStation> = best.into_values().map(|(_, st)| st).collect();
        out.sort_by(|a, b| a.wmo.cmp(&b.wmo));
        out
    })
    .as_slice()
}

fn parse_synop_temp(tok: &str) -> Option<f64> {
    if tok.len() < 5 {
        return None;
    }
    let sign = tok.as_bytes()[1] as char;
    let digits = &tok[2..5];
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v: f64 = digits.parse().ok()?;
    match sign {
        '0' => Some(v / 10.0),
        '1' => Some(-v / 10.0),
        _ => None,
    }
}

fn parse_synop_pressure(tok: &str) -> Option<f64> {
    if tok.len() < 5 {
        return None;
    }
    let digits = &tok[1..5];
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let raw: f64 = digits.parse().ok()?;
    let hpa = if raw < 5000.0 {
        (raw + 10000.0) / 10.0
    } else {
        raw / 10.0
    };
    Some((hpa * 10.0).round() / 10.0)
}

fn parse_synop_visibility(vv: &str) -> Option<f64> {
    if vv.len() != 2 || !vv.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let code: u32 = vv.parse().ok()?;
    let km = match code {
        0 => 0.1,
        1..=50 => code as f64 / 10.0,
        56..=80 => (code - 50) as f64,
        81..=88 => 35.0 + (code - 81) as f64 * 5.0,
        89 => 70.0,
        90 | 91 => 0.05,
        92 => 0.2,
        93 => 0.5,
        94 => 1.0,
        95 => 2.0,
        96 => 4.0,
        97 => 10.0,
        98 => 20.0,
        99 => 50.0,
        _ => return None,
    };
    Some(km * 1000.0)
}

fn parse_synop_precip(token: &str) -> Option<f64> {
    if token.len() < 3 || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let code: u32 = token.parse().ok()?;
    match code {
        0 => Some(0.0),
        1..=988 => Some(code as f64),
        989 => Some(989.0),
        990 => Some(0.0),
        991..=999 => Some((code - 990) as f64 / 10.0),
        _ => None,
    }
}

fn parse_synop_line(
    line: &str,
    st: &SynopStation,
) -> Option<(String, BTreeMap<&'static str, RawValue>)> {
    let parts: Vec<&str> = line.splitn(7, ',').collect();
    if parts.len() < 7 {
        return None;
    }
    let year: i64 = parts[1].trim().parse().ok()?;
    let month: i64 = parts[2].trim().parse().ok()?;
    let day: i64 = parts[3].trim().parse().ok()?;
    let hour: i64 = parts[4].trim().parse().ok()?;
    let minute: i64 = parts[5].trim().parse().ok()?;
    let observed_at = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z");
    let raw = parts[6].trim();
    let tokens: Vec<&str> = raw
        .split_whitespace()
        .map(|t| t.trim_end_matches('='))
        .filter(|t| !t.is_empty())
        .collect();
    let aa = tokens.iter().position(|t| *t == "AAXX")?;
    let header = *tokens.get(aa + 1)?;
    let msg_station = *tokens.get(aa + 2)?;
    if msg_station.len() < 5 || &msg_station[..5] != st.wmo {
        return None;
    }
    let iw = match header.chars().last() {
        Some(value) => value,
        None => '/',
    };
    let rest = tokens.get(aa + 3..)?;
    if rest.is_empty() {
        return None;
    }
    let pos333 = rest.iter().position(|t| *t == "333");
    let pos555 = rest.iter().position(|t| *t == "555");
    let end1 = match pos333.or(pos555) {
        Some(idx) => idx,
        None => rest.len(),
    };
    let sec1 = &rest[..end1];
    if sec1.is_empty() {
        return None;
    }
    let mut values = BTreeMap::new();
    let ixhvv = sec1[0];
    if ixhvv.len() >= 5
        && let Some(v) = parse_synop_visibility(&ixhvv[3..5])
    {
        values.insert(
            "visibility",
            RawValue {
                value: v,
                raw: v.to_string(),
                unit: "m",
            },
        );
    }
    let mut idx = 1usize;
    if let Some(nddff) = sec1.get(idx)
        && nddff.len() >= 5
    {
        let n = nddff.as_bytes()[0] as char;
        if let Some(digit) = n.to_digit(10)
            && (0..=8).contains(&digit)
        {
            let pct = (digit as f64 / 8.0 * 100.0 * 10.0).round() / 10.0;
            values.insert(
                "cloud_cover",
                RawValue {
                    value: pct,
                    raw: pct.to_string(),
                    unit: "%",
                },
            );
        }
        let ff_s = &nddff[3..5];
        let mut ff = if ff_s.bytes().all(|b| b.is_ascii_digit()) {
            ff_s.parse::<f64>().ok()
        } else {
            None
        };
        if ff == Some(99.0)
            && let Some(next) = sec1.get(idx + 1)
            && next.len() >= 5
            && next.starts_with("00")
        {
            let fff = &next[2..5];
            if fff.bytes().all(|b| b.is_ascii_digit())
                && let Ok(v) = fff.parse::<f64>()
            {
                ff = Some(v);
                idx += 1;
            }
        }
        if let Some(ff_v) = ff {
            let (unit, value) = match iw {
                '0' | '1' => ("m/s", ff_v),
                '3' | '4' => ("kt", ff_v),
                _ => ("m/s", ff_v),
            };
            values.insert(
                "wind_speed",
                RawValue {
                    value,
                    raw: Value::from(ff_v).to_string(),
                    unit,
                },
            );
            let dd = &nddff[1..3];
            if dd.bytes().all(|b| b.is_ascii_digit())
                && let Ok(code) = dd.parse::<u32>()
                && (1..=36).contains(&code)
            {
                let deg = if code == 36 {
                    360.0
                } else {
                    code as f64 * 10.0
                };
                values.insert(
                    "wind_direction",
                    RawValue {
                        value: deg,
                        raw: deg.to_string(),
                        unit: "°",
                    },
                );
            }
        }
        idx += 1;
    }
    let mut station_pressure = None;
    let mut sea_pressure = None;
    let mut precip = None;
    while let Some(tok) = sec1.get(idx) {
        idx += 1;
        if tok.len() < 5 {
            continue;
        }
        match tok.as_bytes()[0] as char {
            '1' => {
                if !values.contains_key("air_temperature")
                    && let Some(v) = parse_synop_temp(tok)
                {
                    values.insert(
                        "air_temperature",
                        RawValue {
                            value: v,
                            raw: tok[2..5].to_string(),
                            unit: "°C",
                        },
                    );
                }
            }
            '2' => {
                if !values.contains_key("dew_point")
                    && let Some(v) = parse_synop_temp(tok)
                {
                    values.insert(
                        "dew_point",
                        RawValue {
                            value: v,
                            raw: tok[2..5].to_string(),
                            unit: "°C",
                        },
                    );
                }
            }
            '3' => {
                if station_pressure.is_none() {
                    station_pressure = parse_synop_pressure(tok);
                }
            }
            '4' => {
                if sea_pressure.is_none() {
                    sea_pressure = parse_synop_pressure(tok);
                }
            }
            '6' => {
                if precip.is_none() && tok.len() >= 4 {
                    precip = parse_synop_precip(&tok[1..4]);
                }
            }
            _ => {}
        }
    }
    if let Some(v) = sea_pressure.or(station_pressure) {
        values.insert(
            "pressure",
            RawValue {
                value: v,
                raw: v.to_string(),
                unit: "hPa",
            },
        );
    }
    if let Some(v) = precip {
        values.insert(
            "precipitation",
            RawValue {
                value: v,
                raw: v.to_string(),
                unit: "mm",
            },
        );
    }
    if values.is_empty() {
        None
    } else {
        Some((observed_at, values))
    }
}

fn synop_begin(hours_ago: i64) -> Option<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let stamp = now - hours_ago * 3600;
    let unix = stamp as u64;
    let (year, month, day) = civil_date(unix);
    let sod = unix % 86400;
    Some(format!(
        "{year:04}{month:02}{day:02}{:02}{:02}",
        sod / 3600,
        (sod % 3600) / 60
    ))
}

fn fetch_synop(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let max_dist = radius_km.min(600.0);
    let mut near: Vec<(f64, &SynopStation)> = synop_catalog()
        .iter()
        .filter_map(|st| {
            let dist = distance_km(lat, lon, st.lat, st.lon)?;
            (dist <= max_dist).then_some((dist, st))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(8);
    let Some(begin) = synop_begin(10) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (dist, st) in near {
        if out.len() >= 2 {
            break;
        }
        let url = format!(
            "https://www.ogimet.com/cgi-bin/getsynop?begin={begin}&block={}",
            st.wmo
        );
        let Some(bytes) = http_get_bytes(&url) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('<') {
            continue;
        }
        let mut best: Option<(String, BTreeMap<&'static str, RawValue>)> = None;
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let Some(parsed) = parse_synop_line(line, st) else {
                continue;
            };
            let replace = match &best {
                Some((old_ts, _)) => parsed.0 > *old_ts,
                None => true,
            };
            if replace {
                best = Some(parsed);
            }
        }
        let Some((observed_at, values)) = best else {
            continue;
        };
        if !fresh_iso(&observed_at, 8) {
            continue;
        }
        out.push(StationRead {
            id: format!("ogimet:{}", st.wmo),
            name: st.name.clone(),
            lat: st.lat,
            lon: st.lon,
            distance_km: dist,
            source_id: "ogimet_synop",
            source_label: "OGIMET SYNOP",
            attribution: "OGIMET / WMO SYNOP · public data".to_string(),
            observed_at,
            values,
        });
    }
    out
}

fn erddap_csv_field(raw: &str) -> Option<f64> {
    let t = raw.trim().trim_matches('"');
    if t.is_empty() || t.eq_ignore_ascii_case("nan") || t.eq_ignore_ascii_case("null") {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn erddap_wind_kmh(v: f64, unit: &str) -> f64 {
    let u = unit.to_ascii_lowercase();
    if u.contains("knot") || u == "kt" || u == "kts" {
        v * 1.852
    } else if u.contains("mile") || u.contains("mph") {
        v * 1.609_344
    } else if (u.contains("km") && !u.contains("m/s")) || u.contains("km h") || u.contains("km/h") {
        v
    } else {
        v * 3.6
    }
}

fn erddap_temp_c(v: f64, unit: &str) -> f64 {
    let u = unit.to_ascii_lowercase();
    if u.contains("fahrenheit") || u.contains("degf") || u == "f" {
        (v - 32.0) * 5.0 / 9.0
    } else {
        v
    }
}

fn erddap_pressure_hpa(v: f64, unit: &str) -> f64 {
    let u = unit.to_ascii_lowercase();
    if u.contains("kpa") {
        v * 10.0
    } else if u.contains("pascal") || u == "pa" {
        v / 100.0
    } else if u.contains("bar") && !u.contains("millibar") && !u.contains("mbar") {
        v * 1000.0
    } else {
        v
    }
}

fn erddap_height_m(v: f64, unit: &str) -> f64 {
    let u = unit.to_ascii_lowercase();
    if u == "ft" || u.contains("feet") || u.contains("foot") {
        v * 0.3048
    } else if u.contains("cm") {
        v / 100.0
    } else {
        v
    }
}

fn erddap_precip_mmh(v: f64, unit: &str) -> f64 {
    let u = unit.to_ascii_lowercase();
    if u.contains("mm h") || u.contains("mm/h") {
        v
    } else if u.contains("m s") || u.contains("m/s") {
        v * 3.6e6
    } else {
        v
    }
}

fn erddap_cloud_pct(v: f64, unit: &str) -> f64 {
    let u = unit.to_ascii_lowercase();
    if u.contains("okta") {
        (v / 8.0 * 100.0).clamp(0.0, 100.0)
    } else if v <= 1.0 && (u.contains("fraction") || u.contains("1")) {
        (v * 100.0).clamp(0.0, 100.0)
    } else {
        v.clamp(0.0, 100.0)
    }
}

fn fetch_marine_osmc(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let max_dist = radius_km.min(150.0);
    let secs = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => return Vec::new(),
    };
    let Some(since) = iso_from_unix(secs - 6 * 3600) else {
        return Vec::new();
    };
    let query_radius = max_dist + 15.0;
    let dlat = query_radius / 111.0;
    let dlon = dlat / lat.to_radians().cos().abs().max(0.25);
    let cols = "platform_id,time,latitude,longitude,sst,atmp,slp,windspd,winddir,wvht,clouds,dewpoint,hur,rainfall_rate";
    let query = format!(
        "{cols}&time%3E={since}&latitude%3E={:.4}&latitude%3C={:.4}&longitude%3E={:.4}&longitude%3C={:.4}",
        lat - dlat,
        lat + dlat,
        lon - dlon,
        lon + dlon
    );
    let bases = [
        (
            "https://erddap.aoml.noaa.gov/gdp/erddap/tabledap/OSMC_RealTime.csv",
            2,
        ),
        (
            "https://ingestion-erddap.emodnet-physics.eu/erddap/tabledap/OSMC_REALTIME.csv",
            1,
        ),
    ];
    let mut text = None;
    for (base, timeout) in bases {
        let url = format!("{base}?{query}");
        let Some(bytes) = http_get_bytes_timeout(&url, timeout) else {
            continue;
        };
        let Ok(body) = std::str::from_utf8(&bytes) else {
            continue;
        };
        if body.trim().is_empty() {
            return Vec::new();
        }
        if body.starts_with("platform_id,") || body.starts_with("time,") {
            text = Some(body.to_string());
            break;
        }
    }
    let Some(text) = text else {
        return Vec::new();
    };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(head_line) = lines.next() else {
        return Vec::new();
    };
    let header: Vec<String> = head_line
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .collect();
    let Some(units_line) = lines.next() else {
        return Vec::new();
    };
    let units: Vec<String> = units_line
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .collect();
    let idx = |name: &str| header.iter().position(|h| h == name);
    let (Some(i_time), Some(i_pid), Some(i_lat), Some(i_lon)) = (
        idx("time"),
        idx("platform_id"),
        idx("latitude"),
        idx("longitude"),
    ) else {
        return Vec::new();
    };
    let unit_at = |i: usize| -> &str {
        match units.get(i) {
            Some(u) => u.as_str(),
            None => "",
        }
    };
    let mut latest: HashMap<String, (String, f64, f64, BTreeMap<&'static str, RawValue>)> =
        HashMap::new();
    for line in lines {
        let cols: Vec<&str> = line
            .split(',')
            .map(|s| s.trim().trim_matches('"'))
            .collect();
        let Some(ts) = cols.get(i_time).map(|s| s.trim()) else {
            continue;
        };
        if !fresh_iso(ts, 6) {
            continue;
        }
        let Some(pid) = cols.get(i_pid).and_then(|s| erddap_csv_field(s)) else {
            continue;
        };
        let pid = format!("{pid:.0}");
        let Some(plat) = cols.get(i_lat).and_then(|s| erddap_csv_field(s)) else {
            continue;
        };
        let Some(plon) = cols.get(i_lon).and_then(|s| erddap_csv_field(s)) else {
            continue;
        };
        if let Some((old_ts, _, _, _)) = latest.get(&pid)
            && old_ts.as_str() > ts
        {
            continue;
        }
        let mut values = BTreeMap::new();
        let mut add =
            |field: &'static str, name: &str, unit: &'static str, f: fn(f64, &str) -> f64| {
                let Some(i) = idx(name) else {
                    return;
                };
                let Some(raw) = cols.get(i).and_then(|s| erddap_csv_field(s)) else {
                    return;
                };
                let value = f(raw, unit_at(i));
                values.insert(
                    field,
                    RawValue {
                        value,
                        raw: Value::from(value).to_string(),
                        unit,
                    },
                );
            };
        add("water_temperature", "sst", "°C", erddap_temp_c);
        add("air_temperature", "atmp", "°C", erddap_temp_c);
        add("pressure", "slp", "hPa", erddap_pressure_hpa);
        add("wind_speed", "windspd", "km/h", erddap_wind_kmh);
        add("wave_height", "wvht", "m", erddap_height_m);
        add("dew_point", "dewpoint", "°C", erddap_temp_c);
        add("precipitation", "rainfall_rate", "mm/h", erddap_precip_mmh);
        add("cloud_cover", "clouds", "%", erddap_cloud_pct);
        if let Some(i) = idx("winddir")
            && let Some(raw) = cols.get(i).and_then(|s| erddap_csv_field(s))
        {
            values.insert(
                "wind_direction",
                RawValue {
                    value: raw,
                    raw: Value::from(raw).to_string(),
                    unit: "°",
                },
            );
        }
        if let Some(i) = idx("hur")
            && let Some(raw) = cols.get(i).and_then(|s| erddap_csv_field(s))
        {
            values.insert(
                "relative_humidity",
                RawValue {
                    value: raw,
                    raw: Value::from(raw).to_string(),
                    unit: "%",
                },
            );
        }
        latest.insert(pid, (ts.to_string(), plat, plon, values));
    }
    let mut out = Vec::new();
    for (pid, (ts, plat, plon, values)) in latest {
        if values.is_empty() {
            continue;
        }
        let mut out_lon = plon;
        if out_lon > 180.0 {
            out_lon -= 360.0;
        }
        let Some(dist) = distance_km(lat, lon, plat, out_lon) else {
            continue;
        };
        if dist > max_dist {
            continue;
        }
        out.push(StationRead {
            id: format!("osmc:{pid}"),
            name: format!("OSMC/GTS Station {pid}"),
            lat: plat,
            lon: out_lon,
            distance_km: dist,
            source_id: "emodnet_osmc",
            source_label: "EMODnet Physics OSMC (GTS)",
            attribution: "EMODnet Physics / NOAA AOML GDP · public data".to_string(),
            observed_at: ts,
            values,
        });
    }
    out.sort_by(|a, b| a.distance_km.total_cmp(&b.distance_km));
    out.truncate(3);
    out
}

fn column_index(batch: &arrow::record_batch::RecordBatch, name: &str) -> Option<usize> {
    batch
        .schema()
        .fields()
        .iter()
        .position(|field| field.name() == name)
}

fn column_string(col: &ArrayRef, row: usize) -> Option<String> {
    if col.is_null(row) {
        return None;
    }
    let any = col.as_any();
    if let Some(array) = any.downcast_ref::<StringArray>() {
        return Some(array.value(row).to_string());
    }
    if let Some(array) = any.downcast_ref::<LargeStringArray>() {
        return Some(array.value(row).to_string());
    }
    None
}

fn column_f64(col: &ArrayRef, row: usize) -> Option<f64> {
    if col.is_null(row) {
        return None;
    }
    let any = col.as_any();
    let value = if let Some(a) = any.downcast_ref::<Float64Array>() {
        a.value(row)
    } else if let Some(a) = any.downcast_ref::<Float32Array>() {
        a.value(row) as f64
    } else if let Some(a) = any.downcast_ref::<Int64Array>() {
        a.value(row) as f64
    } else if let Some(a) = any.downcast_ref::<Int32Array>() {
        a.value(row) as f64
    } else if let Some(a) = any.downcast_ref::<Int16Array>() {
        a.value(row) as f64
    } else if let Some(a) = any.downcast_ref::<UInt64Array>() {
        a.value(row) as f64
    } else if let Some(a) = any.downcast_ref::<UInt32Array>() {
        a.value(row) as f64
    } else if let Some(a) = any.downcast_ref::<UInt16Array>() {
        a.value(row) as f64
    } else if let Some(a) = any.downcast_ref::<UInt8Array>() {
        a.value(row) as f64
    } else {
        return None;
    };
    value.is_finite().then_some(value)
}

fn column_time_ms(col: &ArrayRef, row: usize) -> Option<i64> {
    if col.is_null(row) {
        return None;
    }
    let any = col.as_any();
    if let Some(a) = any.downcast_ref::<TimestampNanosecondArray>() {
        return Some(a.value(row) / 1_000_000);
    }
    if let Some(a) = any.downcast_ref::<TimestampMicrosecondArray>() {
        return Some(a.value(row) / 1_000);
    }
    if let Some(a) = any.downcast_ref::<TimestampMillisecondArray>() {
        return Some(a.value(row));
    }
    if let Some(a) = any.downcast_ref::<TimestampSecondArray>() {
        return Some(a.value(row) * 1_000);
    }
    None
}

struct MetaStation {
    id: String,
    name: String,
    lat: f64,
    lon: f64,
}

#[derive(Clone, Default)]
struct MetaObs {
    time_ms: i64,
    temp_c: Option<f64>,
    rhum_pct: Option<f64>,
    prcp_mm: Option<f64>,
    wdir_deg: Option<f64>,
    wspd_kmh: Option<f64>,
    wpgt_kmh: Option<f64>,
    pres_hpa: Option<f64>,
    cldc_pct: Option<f64>,
}

fn meteostat_catalog() -> &'static [MetaStation] {
    static CAT: OnceLock<Vec<MetaStation>> = OnceLock::new();
    CAT.get_or_init(|| {
        let Some(bytes) = http_get_bytes("https://data.meteostat.net/stations.parquet") else {
            eprintln!("meteostat: station catalog fetch void");
            return Vec::new();
        };
        let Ok(reader) = ParquetRecordBatchReaderBuilder::try_new(bytes::Bytes::from(bytes))
            .and_then(|b| b.build())
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for batch in reader.flatten() {
            let (Some(i_id), Some(i_name), Some(i_lat), Some(i_lon)) = (
                column_index(&batch, "id"),
                column_index(&batch, "name"),
                column_index(&batch, "latitude"),
                column_index(&batch, "longitude"),
            ) else {
                continue;
            };
            for row in 0..batch.num_rows() {
                let Some(id) = column_string(batch.column(i_id), row) else {
                    continue;
                };
                let Some(lat) = column_f64(batch.column(i_lat), row) else {
                    continue;
                };
                let Some(lon) = column_f64(batch.column(i_lon), row) else {
                    continue;
                };
                let name = match column_string(batch.column(i_name), row) {
                    Some(value) if !value.is_empty() => value,
                    _ => id.clone(),
                };
                out.push(MetaStation { id, name, lat, lon });
            }
        }
        out
    })
    .as_slice()
}

fn meteostat_observations() -> &'static HashMap<String, MetaObs> {
    static OBS: OnceLock<HashMap<String, MetaObs>> = OnceLock::new();
    OBS.get_or_init(|| {
        let Some(bytes) = http_get_bytes("https://data.meteostat.net/observations.parquet") else {
            eprintln!("meteostat: observations fetch void");
            return HashMap::new();
        };
        let Ok(reader) = ParquetRecordBatchReaderBuilder::try_new(bytes::Bytes::from(bytes))
            .and_then(|b| b.build())
        else {
            return HashMap::new();
        };
        let mut best: HashMap<String, MetaObs> = HashMap::new();
        for batch in reader.flatten() {
            let (Some(i_station), Some(i_time)) = (
                column_index(&batch, "station"),
                column_index(&batch, "time"),
            ) else {
                continue;
            };
            let col = |name: &str| column_index(&batch, name);
            let i_temp = col("temp");
            let i_rhum = col("rhum");
            let i_prcp = col("prcp");
            let i_wdir = col("wdir");
            let i_wspd = col("wspd");
            let i_wpgt = col("wpgt");
            let i_pres = col("pres");
            let i_cldc = col("cldc");
            let station_col = batch.column(i_station);
            let time_col = batch.column(i_time);
            for row in 0..batch.num_rows() {
                let Some(station) = column_string(station_col, row) else {
                    continue;
                };
                let Some(time_ms) = column_time_ms(time_col, row) else {
                    continue;
                };
                let obs = MetaObs {
                    time_ms,
                    temp_c: i_temp.and_then(|i| column_f64(batch.column(i), row)),
                    rhum_pct: i_rhum.and_then(|i| column_f64(batch.column(i), row)),
                    prcp_mm: i_prcp.and_then(|i| column_f64(batch.column(i), row)),
                    wdir_deg: i_wdir.and_then(|i| column_f64(batch.column(i), row)),
                    wspd_kmh: i_wspd.and_then(|i| column_f64(batch.column(i), row)),
                    wpgt_kmh: i_wpgt.and_then(|i| column_f64(batch.column(i), row)),
                    pres_hpa: i_pres.and_then(|i| column_f64(batch.column(i), row)),
                    cldc_pct: i_cldc.and_then(|i| column_f64(batch.column(i), row)),
                };
                let replace = match best.get(&station) {
                    None => true,
                    Some(old) => time_ms > old.time_ms,
                };
                if replace {
                    best.insert(station, obs);
                }
            }
        }
        best
    })
}

fn fetch_meteostat(lat: f64, lon: f64, radius_km: f64) -> Vec<StationRead> {
    let max_dist = radius_km.min(150.0);
    let obs_map = meteostat_observations();
    let mut near: Vec<(f64, &MetaStation)> = meteostat_catalog()
        .iter()
        .filter_map(|st| {
            let dist = distance_km(lat, lon, st.lat, st.lon)?;
            (dist <= max_dist).then_some((dist, st))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(5);
    let mut out = Vec::new();
    for (dist, st) in near {
        let Some(obs) = obs_map.get(&st.id) else {
            continue;
        };
        let Some(observed_at) = iso_from_unix(obs.time_ms / 1000) else {
            continue;
        };
        if !fresh_iso(&observed_at, 6) {
            continue;
        }
        let mut values = BTreeMap::new();
        put_num(&mut values, "air_temperature", obs.temp_c, "°C");
        put_num(&mut values, "relative_humidity", obs.rhum_pct, "%");
        put_num(&mut values, "precipitation", obs.prcp_mm, "mm");
        put_num(&mut values, "wind_direction", obs.wdir_deg, "°");
        put_num(&mut values, "wind_speed", obs.wspd_kmh, "km/h");
        put_num(&mut values, "wind_gust", obs.wpgt_kmh, "km/h");
        put_num(&mut values, "pressure", obs.pres_hpa, "hPa");
        put_num(&mut values, "cloud_cover", obs.cldc_pct, "%");
        if values.is_empty() {
            continue;
        }
        out.push(StationRead {
            id: format!("meteostat:{}", st.id),
            name: st.name.clone(),
            lat: st.lat,
            lon: st.lon,
            distance_km: dist,
            source_id: "meteostat",
            source_label: "Meteostat",
            attribution: "Meteostat (NOAA/DWD/Environment Canada)".to_string(),
            observed_at,
            values,
        });
    }
    out
}

fn parse_metar_json(
    bytes: &[u8],
    block: &RegisterBlock,
    query_lat: f64,
    query_lon: f64,
    radius_km: f64,
) -> Vec<StationRead> {
    let Ok(root) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    let Some(rows) = root.as_array() else {
        return Vec::new();
    };
    let attribution = blocked_attribution(block, "NOAA Aviation Weather Center");
    let mut out = Vec::new();
    for row in rows {
        let Some(id) = row.get("icaoId").and_then(Value::as_str) else {
            continue;
        };
        let Some(lat) = row.get("lat").and_then(Value::as_f64) else {
            continue;
        };
        let Some(lon) = row.get("lon").and_then(Value::as_f64) else {
            continue;
        };
        let Some(distance_km) = distance_km(query_lat, query_lon, lat, lon) else {
            continue;
        };
        if distance_km > radius_km {
            continue;
        }
        let Some(obs_time) = row.get("obsTime").and_then(Value::as_i64) else {
            continue;
        };
        let Some(observed_at) = iso_from_unix(obs_time) else {
            continue;
        };
        let name = match row
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            Some(name) => name,
            None => id,
        };
        let mut values = BTreeMap::new();
        let mut put_num = |field: &'static str, key: &str, unit: &'static str| {
            if let Some(num) = row.get(key).and_then(Value::as_f64)
                && num.is_finite()
            {
                values.insert(
                    field,
                    RawValue {
                        value: num,
                        raw: num.to_string(),
                        unit,
                    },
                );
            }
        };
        put_num("air_temperature", "temp", "°C");
        put_num("dew_point", "dewp", "°C");
        put_num("wind_direction", "wdir", "°");
        put_num("wind_speed", "wspd", "kt");
        put_num("wind_gust", "wgst", "kt");
        put_num("pressure", "altim", "hPa");
        put_num("visibility", "visib", "mi");
        out.push(StationRead {
            id: format!("metar:{id}"),
            name: name.to_string(),
            lat,
            lon,
            distance_km,
            source_id: "aviationweather_metar",
            source_label: "Aviation Weather Center METAR",
            attribution: attribution.clone(),
            observed_at,
            values,
        });
    }
    out
}

fn parse_ndbc_text(
    text: &str,
    station_key: &str,
    coord: &StationCoord,
    block: &RegisterBlock,
    query_lat: f64,
    query_lon: f64,
) -> Option<StationRead> {
    let mut names: Vec<String> = Vec::new();
    let mut data_line = None;
    for line in text.lines() {
        if line.starts_with("#YY") {
            names = line
                .trim_start_matches('#')
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
        } else if line.starts_with('#') || line.trim().is_empty() {
            continue;
        } else {
            data_line = Some(line);
            break;
        }
    }
    let line = data_line?;
    let cells: Vec<&str> = line.split_whitespace().collect();
    if cells.len() < 5 || names.len() < cells.len() {
        return None;
    }
    let year = cells[0].parse::<i64>().ok()?;
    let year = if year < 100 { year + 2000 } else { year };
    let month = cells[1].parse::<i64>().ok()?;
    let day = cells[2].parse::<i64>().ok()?;
    let hour = cells[3].parse::<i64>().ok()?;
    let minute = cells[4].parse::<i64>().ok()?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return None;
    }
    let observed_at = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z");
    let col: HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    let get = |name: &str, unit: &'static str| -> Option<RawValue> {
        let idx = *col.get(name)?;
        raw_value(cells.get(idx)?, unit)
    };
    let mut values = BTreeMap::new();
    let mut put = |field: &'static str, name: &str, unit: &'static str| {
        if let Some(v) = get(name, unit) {
            values.insert(field, v);
        }
    };
    put("wind_direction", "WDIR", "°");
    put("wind_speed", "WSPD", "m/s");
    put("wind_gust", "GST", "m/s");
    put("wave_height", "WVHT", "m");
    put("wave_period", "DPD", "s");
    put("pressure", "PRES", "hPa");
    put("air_temperature", "ATMP", "°C");
    put("water_temperature", "WTMP", "°C");
    put("dew_point", "DEWP", "°C");
    put("visibility", "VIS", "nmi");
    let distance = distance_km(query_lat, query_lon, coord.lat, coord.lon)?;
    Some(StationRead {
        id: station_key.to_string(),
        name: coord.name.clone(),
        lat: coord.lat,
        lon: coord.lon,
        distance_km: distance,
        source_id: "ndbc",
        source_label: "NOAA NDBC",
        attribution: blocked_attribution(block, "NOAA National Data Buoy Center"),
        observed_at,
        values,
    })
}

fn station_json(s: &StationRead) -> Value {
    let mut values = Vec::new();
    let mut gaps = Vec::new();
    for f in &FIELDS {
        match s.values.get(f.key) {
            Some(v) => values.push(json!({
                "key": f.key,
                "label": f.label,
                "value": v.value,
                "raw": v.raw,
                "unit": v.unit,
                "quality": "ok",
                "gap": false,
            })),
            None => {
                gaps.push(Value::String(f.key.to_string()));
                values.push(json!({
                    "key": f.key,
                    "label": f.label,
                    "value": Value::Null,
                    "raw": Value::Null,
                    "unit": f.unit,
                    "quality": "missing",
                    "gap": true,
                }));
            }
        }
    }
    json!({
        "id": s.id,
        "name": s.name,
        "lat": s.lat,
        "lon": s.lon,
        "distance_km": (s.distance_km * 1000.0).round() / 1000.0,
        "source": {
            "id": s.source_id,
            "label": s.source_label,
            "attribution": s.attribution,
        },
        "observed_at": s.observed_at,
        "values": values,
        "gaps": gaps,
    })
}

fn build_payload(
    lat: f64,
    lon: f64,
    radius_km: f64,
    mut stations: Vec<StationRead>,
    generated_at: &str,
) -> Value {
    stations.sort_by(|a, b| a.distance_km.total_cmp(&b.distance_km));
    let station_values: Vec<Value> = stations.iter().map(station_json).collect();
    let mut top_gaps = Vec::new();
    for s in &stations {
        for f in &FIELDS {
            if !s.values.contains_key(f.key) {
                top_gaps.push(json!({
                    "station_id": s.id,
                    "key": f.key,
                    "reason": "not reported",
                }));
            }
        }
    }
    json!({
        "schema": SCHEMA,
        "field": "station_weather",
        "generated_at": generated_at,
        "query": { "lat": lat, "lon": lon, "radius_km": radius_km },
        "stations": station_values,
        "gaps": top_gaps,
    })
}

const STATION_COLLECT_DEADLINE_MS: u64 = 1800;
const STATION_WEATHER_CACHE_TTL_S: u64 = 60;

fn collect_stations(
    _blocks: &[RegisterBlock],
    _coords: &HashMap<String, StationCoord>,
    query_lat: f64,
    query_lon: f64,
    radius_km: f64,
) -> Vec<StationRead> {
    type Fetcher = fn(f64, f64, f64) -> Vec<StationRead>;
    let fetchers: [Fetcher; 11] = [
        fetch_brightsky,
        fetch_dwd_cdc,
        fetch_meteoswiss,
        fetch_metar_bbox,
        fetch_ndbc_active,
        fetch_coops,
        fetch_opensensemap,
        fetch_sensor_community,
        fetch_synop,
        fetch_marine_osmc,
        fetch_meteostat,
    ];
    let (tx, rx) = mpsc::channel::<Vec<StationRead>>();
    for fetcher in fetchers {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fetcher(query_lat, query_lon, radius_km));
        });
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_millis(STATION_COLLECT_DEADLINE_MS);
    let mut stations = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining) {
            Ok(mut part) => stations.append(&mut part),
            Err(_) => break,
        }
    }
    stations
}

static STATION_WEATHER_CACHE: OnceLock<Mutex<HashMap<String, (Instant, Value)>>> = OnceLock::new();

fn station_weather_cache_get(key: &str) -> Option<Value> {
    let cache = STATION_WEATHER_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let guard = cache.lock().ok()?;
    let (at, value) = guard.get(key)?;
    (at.elapsed() <= Duration::from_secs(STATION_WEATHER_CACHE_TTL_S)).then(|| value.clone())
}

fn station_weather_cache_put(key: String, value: &Value) {
    let cache = STATION_WEATHER_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 128 {
            guard.retain(|_, (at, _)| {
                at.elapsed() <= Duration::from_secs(STATION_WEATHER_CACHE_TTL_S)
            });
        }
        guard.insert(key, (Instant::now(), value.clone()));
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = match std::str::from_utf8(&bytes[i + 1..i + 3]) {
                Ok(value) => value,
                Err(_) => "",
            };
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(query: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        out.insert(percent_decode(key), percent_decode(value));
    }
    out
}

fn serve_connection(
    mut stream: std::net::TcpStream,
    blocks: Arc<Vec<RegisterBlock>>,
    coords: Arc<HashMap<String, StationCoord>>,
    default_radius_km: f64,
) {
    let mut request_line = String::new();
    let read = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(e) => {
            eprintln!("connection clone: {e}");
            return;
        }
    })
    .read_line(&mut request_line);
    if let Err(e) = read {
        eprintln!("request read: {e}");
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = match parts.next() {
        Some(value) => value,
        None => "",
    };
    let target = match parts.next() {
        Some(value) => value,
        None => "",
    };
    if method != "GET" && method != "HEAD" {
        let _ = stream.write_all(
            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    if path != "/api/register/station-weather" && path != "/register/station-weather" {
        let body = "{\"error\":\"not found\"}";
        let _ = write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            if method == "HEAD" { "" } else { body }
        );
        return;
    }
    let params = parse_query(query);
    let lat = params
        .get("lat")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| (-90.0..=90.0).contains(v));
    let lon = params
        .get("lon")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| (-180.0..=180.0).contains(v));
    let (Some(lat), Some(lon)) = (lat, lon) else {
        let body = "{\"error\":\"lat and lon must be numeric in range\"}";
        let _ = write!(
            stream,
            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            if method == "HEAD" { "" } else { body }
        );
        return;
    };
    let radius_km = match params.get("radius_km") {
        Some(raw) => match raw
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
        {
            Some(value) => value,
            None => {
                let body = "{\"error\":\"radius_km must be positive\"}";
                let _ = write!(
                    stream,
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    if method == "HEAD" { "" } else { body }
                );
                return;
            }
        },
        None => default_radius_km,
    };
    let cache_key = format!("{lat:.3},{lon:.3},{radius_km:.1}");
    if let Some(payload) = station_weather_cache_get(&cache_key) {
        if let Ok(body) = serde_json::to_string(&payload) {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                if method == "HEAD" { "" } else { body.as_str() }
            );
            return;
        }
    }
    let generated_at = match iso_now() {
        Some(value) => value,
        None => {
            let body = "{\"error\":\"system clock returned void\"}";
            let _ = write!(
                stream,
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                if method == "HEAD" { "" } else { body }
            );
            return;
        }
    };
    let stations = collect_stations(&blocks, &coords, lat, lon, radius_km);
    let payload = build_payload(lat, lon, radius_km, stations, &generated_at);
    station_weather_cache_put(cache_key, &payload);
    let Ok(body) = serde_json::to_string(&payload) else {
        let body = "{\"error\":\"payload serialization returned void\"}";
        let _ = write!(
            stream,
            "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            if method == "HEAD" { "" } else { body }
        );
        return;
    };
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        if method == "HEAD" { "" } else { body.as_str() }
    );
}

fn serve(
    listen_addr: &str,
    blocks: Arc<Vec<RegisterBlock>>,
    coords: Arc<HashMap<String, StationCoord>>,
    default_radius_km: f64,
) -> Result<(), String> {
    std::thread::spawn(|| {
        let _ = dwd10_catalog();
        let _ = swiss_catalog();
        let _ = ndbc_active_catalog();
        let _ = coops_catalog();
        let _ = synop_catalog();
        let _ = meteostat_catalog();
        let _ = meteostat_observations();
    });
    let listener =
        TcpListener::bind(listen_addr).map_err(|e| format!("bind {listen_addr}: {e}"))?;
    eprintln!("register_station_weather: listening on {listen_addr}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let blocks = Arc::clone(&blocks);
                let coords = Arc::clone(&coords);
                std::thread::spawn(move || {
                    serve_connection(stream, blocks, coords, default_radius_km)
                });
            }
            Err(e) => eprintln!("accept returned void: {e}"),
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if has_flag(&args, "-h") || has_flag(&args, "--help") {
        println!("{}", usage());
        return;
    }
    let radius_km = match arg_value(&args, "--radius-km") {
        Some(raw) => match raw
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
        {
            Some(value) => value,
            None => {
                eprintln!("--radius-km reads void");
                std::process::exit(2);
            }
        },
        None => DEFAULT_RADIUS_KM,
    };
    let register_path = match arg_value(&args, "--register") {
        Some(path) => path,
        None if Path::new("phi/sources.tsv").is_file() => "phi/sources.tsv".to_string(),
        None => "phi/measurements.φ".to_string(),
    };
    let blocks = match load_register(&register_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("register: {e}");
            std::process::exit(1);
        }
    };
    let stations_path = match arg_value(&args, "--stations") {
        Some(path) => path,
        None => "phi/stations.tsv".to_string(),
    };
    let coords = match std::fs::read_to_string(&stations_path) {
        Ok(text) => parse_station_blocks(&text),
        Err(e) => {
            eprintln!("stations {stations_path}: {e}");
            HashMap::new()
        }
    };
    if let Some(addr) = arg_value(&args, "--listen") {
        if let Err(e) = serve(&addr, Arc::new(blocks), Arc::new(coords), radius_km) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let lat = match arg_value(&args, "--lat").and_then(|v| v.parse::<f64>().ok()) {
        Some(v) if (-90.0..=90.0).contains(&v) => v,
        _ => {
            eprintln!("--lat <deg> required");
            std::process::exit(2);
        }
    };
    let lon = match arg_value(&args, "--lon").and_then(|v| v.parse::<f64>().ok()) {
        Some(v) if (-180.0..=180.0).contains(&v) => v,
        _ => {
            eprintln!("--lon <deg> required");
            std::process::exit(2);
        }
    };
    let stations = collect_stations(&blocks, &coords, lat, lon, radius_km);
    let generated_at = match iso_now() {
        Some(value) => value,
        None => {
            eprintln!("system clock returned void — no generated_at");
            std::process::exit(1);
        }
    };
    let payload = build_payload(lat, lon, radius_km, stations, &generated_at);
    let text = match serde_json::to_string_pretty(&payload) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("payload serialization returned void: {e}");
            std::process::exit(1);
        }
    };
    if let Some(out) = arg_value(&args, "--out") {
        if let Some(parent) = Path::new(&out).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&out, format!("{text}\n")) {
            eprintln!("write {out}: {e}");
            std::process::exit(1);
        }
        eprintln!(
            "{out}: {} station(s)",
            payload["stations"].as_array().map_or(0, Vec::len)
        );
    } else {
        println!("{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_blocks_keep_fields_in_any_order() {
        let blocks = parse_register(
            "observedProperty cf:air_temperature x Cel\nformat dwd_cdc\naccessURL https://example.test/a.zip\nlicense CC-BY-4.0 https://example.test/license\nharvest tools/x.rs --out a.bin\ntitle example/a.bin\n\n titleless ignored\n",
        );
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].title, "example/a.bin");
        assert_eq!(blocks[0].format, "dwd_cdc");
        assert_eq!(blocks[0].access_urls, vec!["https://example.test/a.zip"]);
        assert_eq!(
            blocks[0].license.as_deref(),
            Some("CC-BY-4.0 https://example.test/license")
        );
        assert!(blocks[1].title.is_empty());
    }

    #[test]
    fn missing_values_stay_null_not_zero() {
        let block = RegisterBlock {
            license: Some("CC-BY-4.0 https://example.test".to_string()),
            ..RegisterBlock::default()
        };
        let mut values = BTreeMap::new();
        values.insert(
            "air_temperature",
            RawValue {
                value: -0.4,
                raw: "-0.4".to_string(),
                unit: "°C",
            },
        );
        let station = StationRead {
            id: "test:1".to_string(),
            name: "Test".to_string(),
            lat: 52.0,
            lon: 8.0,
            distance_km: 7.0,
            source_id: "test",
            source_label: "Test Source",
            attribution: blocked_attribution(&block, "Test Source"),
            observed_at: "2026-12-23T02:00:00Z".to_string(),
            values,
        };
        let json = station_json(&station);
        let values = json["values"].as_array().unwrap();
        let temp = values
            .iter()
            .find(|v| v["key"] == "air_temperature")
            .unwrap();
        assert_eq!(temp["raw"], "-0.4");
        assert_eq!(temp["gap"], false);
        let pressure = values.iter().find(|v| v["key"] == "pressure").unwrap();
        assert!(pressure["value"].is_null());
        assert!(pressure["raw"].is_null());
        assert_eq!(pressure["quality"], "missing");
        assert_eq!(pressure["gap"], true);
        assert!(
            json["gaps"]
                .as_array()
                .unwrap()
                .contains(&Value::String("pressure".to_string()))
        );
    }

    #[test]
    fn metar_parser_rounds_distance_and_preserves_gaps() {
        let body = br#"[{"icaoId":"EDDF","obsTime":1797992400,"temp":3,"wspd":2,"altim":1019,"lat":50.045,"lon":8.598,"name":"Frankfurt"}]"#;
        let block = RegisterBlock {
            license: Some("LicenseRef-PD-USGov https://example.test".to_string()),
            ..RegisterBlock::default()
        };
        let rows = parse_metar_json(body, &block, 50.0, 8.6, 250.0);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, "metar:EDDF");
        assert_eq!(row.values["air_temperature"].raw, "3");
        assert_eq!(row.values["wind_speed"].unit, "kt");
        assert!(!row.values.contains_key("dew_point"));
        assert!((row.distance_km - 5.03).abs() < 0.1);
    }

    #[test]
    fn ndbc_parser_reads_the_latest_row_and_units() {
        let text = "#YY MM DD hh mm WDIR WSPD GST WVHT DPD APD MWD PRES ATMP WTMP DEWP VIS PTDY TIDE\n#yr mo dy hr mn degT m/s m/s m sec sec degT hPa degC degC degC nmi hPa ft\n2026 12 23 02 10 90 7.0 8.0 2.3 MM 6.4 75 1014.4 24.6 26.0 21.6 10.0 MM MM\n";
        let coord = StationCoord {
            name: "WESTERN HAWAII".to_string(),
            lat: 19.151,
            lon: -160.617,
        };
        let block = RegisterBlock {
            license: Some("LicenseRef-PD-USGov https://example.test".to_string()),
            ..RegisterBlock::default()
        };
        let row = parse_ndbc_text(text, "ndbc:51003", &coord, &block, 19.151, -160.617).unwrap();
        assert_eq!(row.observed_at, "2026-12-23T02:10:00Z");
        assert_eq!(row.values["air_temperature"].raw, "24.6");
        assert_eq!(row.values["air_temperature"].unit, "°C");
        assert_eq!(row.values["pressure"].raw, "1014.4");
        assert_eq!(row.values["visibility"].unit, "nmi");
        assert!(!row.values.contains_key("wave_period"));
    }

    #[test]
    fn synop_helpers_decode_measurement_groups() {
        assert_eq!(parse_synop_temp("10123"), Some(12.3));
        assert_eq!(parse_synop_temp("11023"), Some(-2.3));
        assert_eq!(parse_synop_pressure("40150"), Some(1015.0));
        assert_eq!(parse_synop_pressure("30123"), Some(1012.3));
        assert_eq!(parse_synop_visibility("10"), Some(1000.0));
        assert_eq!(parse_synop_visibility("99"), Some(50_000.0));
        assert_eq!(parse_synop_precip("005"), Some(5.0));
        assert_eq!(parse_synop_precip("995"), Some(0.5));
    }

    #[test]
    fn distance_is_zero_at_the_same_point() {
        let same = distance_km(51.2993, 11.8538, 51.2993, 11.8538).unwrap();
        assert!(same < 1e-9);
        let d = distance_km(51.2993, 11.8538, 52.9336, 8.2370).unwrap();
        assert!((d - 307.0).abs() < 2.0);
    }
}
