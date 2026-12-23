use omegaflow::archivar::civil_date;
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::inflate::inflate;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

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

fn iso_from_ymd(year: i64, month: i64, day: i64) -> Option<String> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}T00:00:00Z"))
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

fn zip_text_by_prefix(data: &[u8], prefix: &str, suffix: &str) -> Option<String> {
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
        if name.starts_with(prefix) && name.ends_with(suffix) {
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

fn parse_dwd_zip(bytes: &[u8], block: &RegisterBlock) -> Option<StationRead> {
    let geo_text = zip_text_by_prefix(bytes, "Metadaten_Geographie_", ".txt")?;
    let product_text = zip_text_by_prefix(bytes, "produkt_klima_tag_", ".txt")?;
    if geo_text.is_empty() || product_text.is_empty() {
        return None;
    }

    let mut station_id = String::new();
    let mut station_name = String::new();
    let mut lat = None;
    let mut lon = None;
    for line in geo_text.lines() {
        let cols: Vec<&str> = line.split(';').collect();
        if cols.len() < 7 {
            continue;
        }
        let Ok(id) = cols[0].trim().parse::<u32>() else {
            continue;
        };
        let Ok(la) = cols[2].trim().parse::<f64>() else {
            continue;
        };
        let Ok(lo) = cols[3].trim().parse::<f64>() else {
            continue;
        };
        station_id = format!("{id:05}");
        lat = Some(la);
        lon = Some(lo);
        station_name = cols[6].trim().to_string();
    }
    let (Some(lat), Some(lon)) = (lat, lon) else {
        return None;
    };
    if station_id.is_empty() {
        return None;
    }

    let mut last_row: Option<(String, Vec<String>)> = None;
    for line in product_text.lines() {
        if !line.contains(';') {
            continue;
        }
        let cols: Vec<String> = line.split(';').map(|s| s.trim().to_string()).collect();
        if cols.len() < 17 || cols[0].parse::<u32>().is_err() || cols[1].len() < 8 {
            continue;
        }
        last_row = Some((cols[0].clone(), cols));
    }
    let (_, cols) = last_row?;
    let date = cols[1].as_str();
    let year = date.get(0..4)?.parse::<i64>().ok()?;
    let month = date.get(4..6)?.parse::<i64>().ok()?;
    let day = date.get(6..8)?.parse::<i64>().ok()?;
    let observed_at = iso_from_ymd(year, month, day)?;

    let mut values = BTreeMap::new();
    let mut put = |field: &'static str, col: usize, unit: &'static str| {
        if let Some(cols) = cols.get(col)
            && let Some(v) = raw_value(cols, unit)
        {
            values.insert(field, v);
        }
    };
    put("wind_gust", 3, "m/s");
    put("wind_speed", 4, "m/s");
    put("precipitation", 6, "mm");
    put("cloud_cover", 10, "%");
    put("pressure", 12, "hPa");
    put("air_temperature", 13, "°C");
    put("relative_humidity", 14, "%");

    Some(StationRead {
        id: format!("dwd:{station_id}"),
        name: if station_name.is_empty() {
            format!("DWD {station_id}")
        } else {
            station_name
        },
        lat,
        lon,
        distance_km: 0.0,
        source_id: "dwd_cdc",
        source_label: "DWD CDC",
        attribution: blocked_attribution(block, "Deutscher Wetterdienst (DWD CDC)"),
        observed_at,
        values,
    })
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

fn collect_stations(
    blocks: &[RegisterBlock],
    coords: &HashMap<String, StationCoord>,
    query_lat: f64,
    query_lon: f64,
    radius_km: f64,
) -> Vec<StationRead> {
    let mut stations = Vec::new();

    if let Some(block) = blocks
        .iter()
        .find(|b| b.harvest.iter().any(|h| h.contains("dwd_cdc_compiler.rs")))
        && let Some(url) = block.access_urls.iter().find(|u| u.ends_with(".zip"))
    {
        match fetch_raw_bytes(url) {
            Some(bytes) => {
                if let Some(mut st) = parse_dwd_zip(&bytes, block)
                    && let Some(distance) = distance_km(query_lat, query_lon, st.lat, st.lon)
                {
                    st.distance_km = distance;
                    if st.distance_km <= radius_km {
                        stations.push(st);
                    }
                }
            }
            None => eprintln!("dwd_cdc: fetch void ({url})"),
        }
    }

    if let Some(block) = blocks
        .iter()
        .find(|b| b.title.contains("aviationweather.gov/api-data-metar-"))
        && let Some(url) = block
            .access_urls
            .iter()
            .find(|u| u.contains("/api/data/metar?"))
    {
        match fetch_raw_bytes(url) {
            Some(bytes) => {
                stations.extend(parse_metar_json(
                    &bytes, block, query_lat, query_lon, radius_km,
                ));
            }
            None => eprintln!("aviationweather_metar: fetch void ({url})"),
        }
    }

    for block in blocks {
        if block.format != "fixed_19_met" || !block.title.starts_with("ndbc:") {
            continue;
        }
        let Some(coord) = coords.get(&block.title) else {
            continue;
        };
        if distance_km(query_lat, query_lon, coord.lat, coord.lon).is_none_or(|d| d > radius_km) {
            continue;
        }
        let Some(url) = block
            .access_urls
            .iter()
            .find(|u| u.contains("/data/realtime2/"))
            .or_else(|| block.access_urls.first())
        else {
            continue;
        };
        match fetch_raw_bytes(url) {
            Some(bytes) => {
                if let Ok(text) = std::str::from_utf8(&bytes)
                    && let Some(st) =
                        parse_ndbc_text(text, &block.title, coord, block, query_lat, query_lon)
                    && st.distance_km <= radius_km
                {
                    stations.push(st);
                }
            }
            None => eprintln!("{}: fetch void ({url})", block.title),
        }
    }

    stations
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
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
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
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
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        let _ = stream.write_all(
            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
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

    fn stored_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, data) in entries {
            let payload = data.as_bytes();
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(payload);
        }
        out
    }

    #[test]
    fn dwd_zip_parser_reads_station_metadata_and_latest_row() {
        let zip = stored_zip(&[
            (
                "Metadaten_Geographie_00044.txt",
                "Stations_id;Stationshoehe;Geogr.Breite;Geogr.Laenge;von_datum;bis_datum;Stationsname\n    44;   44.00; 52.9336;  8.2370;20070401;        ;Grossenkneten\n",
            ),
            (
                "produkt_klima_tag_20250620_20261221_00044.txt",
                "STATIONS_ID;MESS_DATUM;QN_3;  FX;  FM;QN_4; RSK;RSKF; SDK;SHK_TAG;  NM; VPM;  PM; TMK; UPM; TXK; TNK; TGK;eor\n         44;20261221;-999;-999;-999;    1;   0.0;   4;-999;   0;  -999;   8.7;    -999;    5.1;   98.13;    7.4;   -0.4;   -1.9;eor\n",
            ),
        ]);
        let block = RegisterBlock {
            license: Some("CC-BY-4.0 https://example.test".to_string()),
            ..RegisterBlock::default()
        };
        let station = parse_dwd_zip(&zip, &block).unwrap();
        assert_eq!(station.id, "dwd:00044");
        assert_eq!(station.name, "Grossenkneten");
        assert_eq!(station.lat, 52.9336);
        assert_eq!(station.lon, 8.2370);
        assert_eq!(station.observed_at, "2026-12-21T00:00:00Z");
        assert_eq!(station.values["air_temperature"].raw, "5.1");
        assert_eq!(station.values["relative_humidity"].raw, "98.13");
        assert_eq!(station.values["precipitation"].raw, "0.0");
        assert!(!station.values.contains_key("pressure"));
        assert!(!station.values.contains_key("wind_speed"));
    }

    #[test]
    fn distance_is_zero_at_the_same_point() {
        let same = distance_km(51.2993, 11.8538, 51.2993, 11.8538).unwrap();
        assert!(same < 1e-9);
        let d = distance_km(51.2993, 11.8538, 52.9336, 8.2370).unwrap();
        assert!((d - 307.0).abs() < 2.0);
    }
}
