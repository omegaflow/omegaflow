use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use omegaflow::archivar::eop;
use omegaflow::archivar::geoid::{GeoidModel, WGS84_OMEGA, exact_radius};
use omegaflow::archivar::gfc::GfcModel;
use omegaflow::archivar::membrane::embedded_lsk;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::{
    C_LIGHT, RetryPolicy, civil_date, fetch_raw_bytes_headers_with, parse_iso_tdb, receiver_model,
};
use omegaflow::mathematikerin::receiver::icrs_to_itrf;

const SCHEMA: &str = "omegaflow.icrs_query/v1";
const ENCLOSURE_VERSION: &str = "1";
const MODEL_VERSION: &str = "channel-descriptor-v1";
const CATALOG_VERSION: &str = "phi/sources.tsv";
const EPHEMERIS_VERSION: &str = "receiver-iau2006-2000a";
const EOP_VERSION: &str = "src/archivar/kernels/eop.tsv";
const LSK_VERSION: &str = "src/archivar/kernels/naif0012.tls";
const DEFAULT_RADIUS_KM: f64 = 250.0;
const FIXTURE_T_STR: &str = "820454400.000";
const FIXTURE_QUERY_JSON: &str = r#"{"frame":"ICRS","timeScale":"TDB","t":820454400.0,"mode":"time_slice","worldline":{"kind":"point","frame":"ICRS","body":"__BODY__","center":"__BODY__","position_m":[3800000.0,1200000.0,5100000.0],"velocity_m_s":[0.0,0.0,0.0]},"delta_t":{"latency_s":0.0,"uncertainty_s":1.0},"aperture":null,"select":["station_weather"],"limit":{"max_series":null,"max_cells":null,"cursor":null}}"#;
const WGS84_A_M: f64 = 6_378_137.0;
const WGS84_F: f64 = 1.0 / 298.257_223_563;
const FIXTURE_STATUSES: [&str; 9] = [
    "measured",
    "interpolated",
    "predicted",
    "pending",
    "pending_model",
    "absent",
    "no_coverage",
    "truncated",
    "mixed",
];

#[derive(Clone, Debug)]
struct WorldPoint {
    t: f64,
    pos: [f64; 3],
    vel: [f64; 3],
}

#[derive(Clone, Debug)]
struct Query {
    frame: String,
    time_scale: String,
    t: f64,
    mode: String,
    body: String,
    center: String,
    worldline_kind: String,
    pos: [f64; 3],
    vel: [f64; 3],
    points: Vec<WorldPoint>,
    latency_s: f64,
    uncertainty_s: f64,
    aperture_m: Option<f64>,
    select: Vec<String>,
    max_series: Option<usize>,
    max_cells: Option<u64>,
    cursor: Option<String>,
}

#[derive(Debug)]
struct QueryError {
    status: u16,
    code: &'static str,
    message: String,
}

trait QueryTimeFallback {
    fn as_tdb_string(self, q: &Query) -> String;
}

impl QueryTimeFallback for Option<f64> {
    fn as_tdb_string(self, q: &Query) -> String {
        match self {
            Some(v) => format!("{v:.6}"),
            None => q.t_string(),
        }
    }
}

fn bad(code: &'static str, message: impl Into<String>) -> QueryError {
    QueryError {
        status: 400,
        code,
        message: message.into(),
    }
}

fn unprocessable(code: &'static str, message: impl Into<String>) -> QueryError {
    QueryError {
        status: 422,
        code,
        message: message.into(),
    }
}

fn service(code: &'static str, message: impl Into<String>) -> QueryError {
    QueryError {
        status: 503,
        code,
        message: message.into(),
    }
}

fn arr3(value: Option<&Value>, key: &str) -> Option<[f64; 3]> {
    let arr = value?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    let mut out = [0.0f64; 3];
    for (i, item) in arr.iter().enumerate() {
        let n = item.as_f64()?;
        if !n.is_finite() {
            return None;
        }
        out[i] = n;
    }
    let _ = key;
    Some(out)
}

const SUPPORTED_SELECTS: [&str; 9] = [
    "station_weather",
    "ground_magnetic_field",
    "water_level",
    "solar_wind",
    "kp_index",
    "solar_wind_kp",
    "planetary_surface",
    "gravity_field",
    "geoid",
];
const FIELD_FIXTURES: [&str; 8] = [
    "ground_magnetic_field",
    "water_level",
    "solar_wind",
    "kp_index",
    "solar_wind_kp",
    "planetary_surface",
    "gravity_field",
    "geoid",
];
const INTERMAGNET_HAPI_BASE: &str =
    "https://imag-data.bgs.ac.uk/GIN_V1/hapi/data?id=sod/best-avail/PT1M/xyzf";
const PEGELONLINE_BASE: &str = "https://pegelonline.wsv.de/webservices/rest-api/v2";
const SWPC_WIND_URL: &str = "https://services.swpc.noaa.gov/json/rtsw/rtsw_wind_1m.json";
const SWPC_MAG_URL: &str = "https://services.swpc.noaa.gov/json/rtsw/rtsw_mag_1m.json";
const SWPC_KP_URL: &str = "https://services.swpc.noaa.gov/products/noaa-planetary-k-index.json";
const MOLA_MEGDR_URL: &str = "https://pds-geosciences.wustl.edu/mgs/mgs-m-mola-5-megdr-l3-v1/mgsl_300x/meg004/megt90n000cb.img";
const PLANETARY_SURFACE_NAIF_ID: i32 = 4;
const EGM96_URL: &str = "https://icgem.gfz.de/getmodel/gfc/971b0a3b49a497910aad23cd85e066d4cd9af0aeafe7ce6301a696bed8570be3/EGM96.gfc";
const EGM96_SHA256: &str = "5247a9e9c316dd2c8f8fd491d53be0e163cb5cb3676b021754240cc9e44cb43b";
const GRAVITY_CACHE_TTL_DEFAULT_S: u64 = 30 * 24 * 60 * 60;
const GRAVITY_FETCH_TIMEOUT_DEFAULT_S: u64 = 20;
const GRAVITY_PREWARM_TIMEOUT_S: u64 = 300;
const MOLA_MEGDR_SHA256: &str = "25f16fb7aaf857898dcf98bc4f841341a24f8b9f7e98453ca083bc45d897ca2c";

fn parse_worldline(
    root: &Map<String, Value>,
    allow_planetary: bool,
) -> Result<
    (
        String,
        String,
        String,
        [f64; 3],
        [f64; 3],
        Vec<WorldPoint>,
        f64,
    ),
    QueryError,
> {
    let wl = root
        .get("worldline")
        .and_then(Value::as_object)
        .ok_or_else(|| bad("invalid_worldline", "worldline object required"))?;
    let kind = wl
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("point")
        .to_string();
    if kind != "point" && kind != "worldline" {
        return Err(bad(
            "invalid_worldline",
            "worldline.kind must be point or worldline",
        ));
    }
    if let Some(frame) = wl.get("frame").and_then(Value::as_str) {
        if frame != "ICRS" {
            return Err(bad("invalid_worldline", "worldline.frame must be ICRS"));
        }
    }
    let body = wl
        .get("body")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            bad(
                "invalid_worldline",
                "worldline.body is required (declared receiver body)",
            )
        })?
        .to_ascii_lowercase();
    let center = wl
        .get("center")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            bad(
                "invalid_worldline",
                "worldline.center is required (declared receiver center)",
            )
        })?
        .to_ascii_lowercase();
    let planetary_target = allow_planetary
        && planetary_surface_body().as_deref() == Some(body.as_str())
        && center == body;
    if center != body || (receiver_model(&body).is_none() && !planetary_target) {
        return Err(unprocessable(
            "unsupported_receiver_body",
            "query requires a declared receiver body with an IAU receiver model and center equal to that body (or the declared planetary_surface body)",
        ));
    }

    if kind == "worldline" {
        let arr = wl
            .get("points")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("invalid_worldline", "worldline.points required"))?;
        if arr.len() < 2 {
            return Err(bad(
                "invalid_worldline",
                "worldline.points needs at least 2 points",
            ));
        }
        let mut points = Vec::with_capacity(arr.len());
        let mut prev = f64::NEG_INFINITY;
        for item in arr {
            let obj = item
                .as_object()
                .ok_or_else(|| bad("invalid_worldline", "worldline point must be an object"))?;
            let t = obj
                .get("t")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .ok_or_else(|| bad("invalid_worldline", "worldline point t required"))?;
            if t < prev {
                return Err(bad(
                    "invalid_worldline",
                    "worldline points must be sorted by t",
                ));
            }
            prev = t;
            let pos = arr3(obj.get("position_m"), "position_m")
                .ok_or_else(|| bad("invalid_worldline", "worldline point position_m required"))?;
            let vel = arr3(obj.get("velocity_m_s"), "velocity_m_s")
                .ok_or_else(|| bad("invalid_worldline", "worldline point velocity_m_s required"))?;
            points.push(WorldPoint { t, pos, vel });
        }
        return Ok((kind, body, center, [0.0; 3], [0.0; 3], points, 0.0));
    }

    let pos = arr3(wl.get("position_m"), "position_m").ok_or_else(|| {
        bad(
            "invalid_worldline",
            "worldline.position_m [x,y,z] in metres required",
        )
    })?;
    let vel = arr3(wl.get("velocity_m_s"), "velocity_m_s").ok_or_else(|| {
        bad(
            "invalid_worldline",
            "worldline.velocity_m_s [vx,vy,vz] required",
        )
    })?;
    Ok((kind, body, center, pos, vel, Vec::new(), 0.0))
}

fn parse_query_text(text: &str) -> Result<Query, QueryError> {
    let root: Value = serde_json::from_str(text)
        .map_err(|e| bad("invalid_json", format!("request body is not JSON: {e}")))?;
    let obj = root
        .as_object()
        .ok_or_else(|| bad("invalid_json", "request body must be a JSON object"))?;

    let frame = obj
        .get("frame")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("invalid_frame", "frame: ICRS required"))?
        .to_string();
    if frame != "ICRS" {
        return Err(bad("invalid_frame", "frame must be ICRS"));
    }
    let time_scale = obj
        .get("timeScale")
        .and_then(Value::as_str)
        .or_else(|| obj.get("time_scale").and_then(Value::as_str))
        .ok_or_else(|| bad("invalid_time_scale", "timeScale: TDB required"))?
        .to_string();
    if time_scale != "TDB" {
        return Err(bad("invalid_time_scale", "timeScale must be TDB"));
    }
    let t = obj
        .get("t")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| {
            bad(
                "invalid_t",
                "t: finite TDB seconds since J2000 (JD 2451545.0 TDB) required",
            )
        })?;
    let mode = obj
        .get("mode")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            bad(
                "invalid_mode",
                "mode required: past_light_cone | time_slice | forecast",
            )
        })?
        .to_string();
    if !matches!(mode.as_str(), "past_light_cone" | "time_slice" | "forecast") {
        return Err(bad(
            "invalid_mode",
            "mode must be past_light_cone, time_slice or forecast",
        ));
    }

    let select = match obj.get("select") {
        None | Some(Value::Null) => vec!["station_weather".to_string()],
        Some(Value::Array(items)) if !items.is_empty() => {
            let mut out = Vec::new();
            for item in items {
                let s = item
                    .as_str()
                    .ok_or_else(|| bad("invalid_select", "select items must be strings"))?;
                if !SUPPORTED_SELECTS.contains(&s) {
                    return Err(bad(
                        "invalid_select",
                        "select supports station_weather, ground_magnetic_field, water_level, solar_wind, kp_index, solar_wind_kp, planetary_surface, gravity_field, geoid",
                    ));
                }
                if out.iter().any(|x| x == s) {
                    return Err(bad("invalid_select", "select fields must be unique"));
                }
                out.push(s.to_string());
            }
            out
        }
        _ => {
            return Err(bad(
                "invalid_select",
                "select must be a non-empty string array",
            ));
        }
    };
    let allow_planetary = select.iter().any(|s| s == "planetary_surface");
    let (worldline_kind, body, center, mut pos, mut vel, points, _) =
        parse_worldline(obj, allow_planetary)?;
    if worldline_kind == "worldline" {
        let first = points
            .first()
            .ok_or_else(|| bad("invalid_worldline", "empty worldline"))?;
        let last = points
            .last()
            .ok_or_else(|| bad("invalid_worldline", "empty worldline"))?;
        if t < first.t || t > last.t {
            return Err(unprocessable(
                "time_outside_worldline",
                "t is outside the declared receiver worldline segment",
            ));
        }
        for pair in points.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            if t >= a.t && t <= b.t {
                let span = b.t - a.t;
                let frac = if span > 0.0 { (t - a.t) / span } else { 0.0 };
                for i in 0..3 {
                    pos[i] = a.pos[i] + (b.pos[i] - a.pos[i]) * frac;
                    vel[i] = a.vel[i] + (b.vel[i] - a.vel[i]) * frac;
                }
                break;
            }
        }
    }

    let delta = obj
        .get("delta_t")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            bad(
                "invalid_delta_t",
                "delta_t {latency_s, uncertainty_s} required",
            )
        })?;
    let latency_s = delta
        .get("latency_s")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| {
            bad(
                "invalid_delta_t",
                "delta_t.latency_s: finite number >= 0 required",
            )
        })?;
    let uncertainty_s = delta
        .get("uncertainty_s")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| {
            bad(
                "invalid_delta_t",
                "delta_t.uncertainty_s: finite number >= 0 required",
            )
        })?;

    let aperture_m = match obj.get("aperture") {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => n.as_f64().filter(|v| v.is_finite() && *v > 0.0),
        Some(Value::Object(a)) => a
            .get("extent_m")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0),
        _ => None,
    };
    if matches!(
        obj.get("aperture"),
        Some(Value::Number(_)) | Some(Value::Object(_))
    ) && aperture_m.is_none()
    {
        return Err(bad(
            "invalid_aperture",
            "aperture must be positive finite extent_m",
        ));
    }

    let mut max_series = None;
    let mut max_cells = None;
    let mut cursor = None;
    if let Some(limit) = obj.get("limit") {
        let lim = limit
            .as_object()
            .ok_or_else(|| bad("invalid_limit", "limit must be an object"))?;
        if let Some(v) = lim.get("max_series") {
            if !v.is_null() {
                let n = v.as_u64().filter(|n| *n > 0).ok_or_else(|| {
                    bad(
                        "invalid_limit",
                        "limit.max_series must be a positive integer",
                    )
                })?;
                max_series = Some(n as usize);
            }
        }
        if let Some(v) = lim.get("max_cells") {
            if !v.is_null() {
                let n = v.as_u64().filter(|n| *n > 0).ok_or_else(|| {
                    bad(
                        "invalid_limit",
                        "limit.max_cells must be a positive integer",
                    )
                })?;
                max_cells = Some(n);
            }
        }
        if let Some(v) = lim.get("cursor") {
            if !v.is_null() {
                cursor = Some(
                    v.as_str()
                        .ok_or_else(|| bad("invalid_limit", "limit.cursor must be a string"))?
                        .to_string(),
                );
            }
        }
    }

    Ok(Query {
        frame,
        time_scale,
        t,
        mode,
        body,
        center,
        worldline_kind,
        pos,
        vel,
        points,
        latency_s,
        uncertainty_s,
        aperture_m,
        select,
        max_series,
        max_cells,
        cursor,
    })
}

impl Query {
    fn to_json(&self) -> Value {
        let worldline = if self.worldline_kind == "worldline" {
            json!({
                "kind": "worldline",
                "frame": "ICRS",
                "body": self.body,
                "center": self.center,
                "points": self.points.iter().map(|p| json!({
                    "t": p.t,
                    "position_m": p.pos,
                    "velocity_m_s": p.vel,
                })).collect::<Vec<_>>(),
            })
        } else {
            json!({
                "kind": "point",
                "frame": "ICRS",
                "body": self.body,
                "center": self.center,
                "position_m": self.pos,
                "velocity_m_s": self.vel,
            })
        };
        json!({
            "frame": self.frame,
            "timeScale": self.time_scale,
            "t": self.t,
            "mode": self.mode,
            "worldline": worldline,
            "delta_t": {
                "latency_s": self.latency_s,
                "uncertainty_s": self.uncertainty_s,
            },
            "aperture": self.aperture_m.map(|m| json!({"extent_m": m})),
            "select": self.select,
            "limit": {
                "max_series": self.max_series,
                "max_cells": self.max_cells,
                "cursor": self.cursor,
            },
        })
    }

    fn t_string(&self) -> String {
        format!("{:.6}", self.t)
    }
}

fn ecef_to_geodetic(p: [f64; 3]) -> Option<(f64, f64, f64)> {
    if !p.iter().all(|v| v.is_finite()) {
        return None;
    }
    let x = p[0];
    let y = p[1];
    let z = p[2];
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let p_xy = (x * x + y * y).sqrt();
    let lon = y.atan2(x);
    let mut lat = z.atan2(p_xy * (1.0 - e2));
    for _ in 0..8 {
        let sl = lat.sin();
        let n = WGS84_A_M / (1.0 - e2 * sl * sl).sqrt();
        let next = (z + e2 * n * sl).atan2(p_xy);
        if (next - lat).abs() < 1e-14 {
            lat = next;
            break;
        }
        lat = next;
    }
    let sl = lat.sin();
    let cl = lat.cos();
    let n = WGS84_A_M / (1.0 - e2 * sl * sl).sqrt();
    let alt = if cl.abs() > 1e-9 {
        p_xy / cl - n
    } else {
        z.abs() - n * (1.0 - e2)
    };
    if !(lat.is_finite() && lon.is_finite() && alt.is_finite()) {
        return None;
    }
    Some((lat.to_degrees(), lon.to_degrees(), alt))
}

#[cfg(test)]
fn geodetic_to_ecef(lat_deg: f64, lon_deg: f64, alt_m: f64) -> Option<[f64; 3]> {
    if !(lat_deg.is_finite() && lon_deg.is_finite() && alt_m.is_finite()) {
        return None;
    }
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let sl = lat.sin();
    let n = WGS84_A_M / (1.0 - e2 * sl * sl).sqrt();
    Some([
        (n + alt_m) * lat.cos() * lon.cos(),
        (n + alt_m) * lat.cos() * lon.sin(),
        (n * (1.0 - e2) + alt_m) * sl,
    ])
}

fn receiver_geodetic(q: &Query) -> Result<(f64, f64, f64), QueryError> {
    let lsk = embedded_lsk().ok_or_else(|| {
        service(
            "lsk_absent",
            "embedded naif0012 leap-second table unreadable",
        )
    })?;
    let unix_utc = lsk.tdb_to_unix(q.t).ok_or_else(|| {
        unprocessable(
            "time_outside_lsk",
            "t is outside the embedded leap-second table",
        )
    })?;
    let mjd_utc = unix_utc / 86400.0 + 40587.0;
    let sample = eop::kernel()
        .and_then(|series| series.at(mjd_utc))
        .ok_or_else(|| {
            unprocessable(
                "time_outside_eop",
                "no EOP row for t; receiver fold stays absent",
            )
        })?;
    let utc_jd = unix_utc / 86400.0 + 2_440_587.5;
    let ut1_jd = utc_jd + sample.ut1_utc_s / 86400.0;
    let tdb_jd = q.t / 86400.0 + 2_451_545.0;
    let pos_km = [q.pos[0] / 1000.0, q.pos[1] / 1000.0, q.pos[2] / 1000.0];
    let itrf_km = icrs_to_itrf(pos_km, ut1_jd, tdb_jd, &sample)
        .ok_or_else(|| unprocessable("fold_absent", "ICRS->ITRF receiver fold returned absent"))?;
    let ecef_m = [
        itrf_km[0] * 1000.0,
        itrf_km[1] * 1000.0,
        itrf_km[2] * 1000.0,
    ];
    ecef_to_geodetic(ecef_m).ok_or_else(|| {
        unprocessable(
            "fold_absent",
            "ITRF vector does not map to geodetic coordinates",
        )
    })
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

fn query_hash(q: &Query) -> String {
    let text = match serde_json::to_string(&q.to_json()) {
        Ok(text) => text,
        Err(_) => String::new(),
    };
    format!("sha256:{}", sha256_hex(text.as_bytes()))
}

fn source_license(source_id: &str, attribution: &str) -> Value {
    let lower = attribution.to_ascii_lowercase();
    let id = if lower.contains("cc-by-nc-4.0") {
        "CC-BY-NC-4.0"
    } else if lower.contains("dl-de-zero-2.0") || lower.contains("dl-de->zero-2.0") {
        "DL-DE-ZERO-2.0"
    } else if lower.contains("cc-by-4.0") {
        "CC-BY-4.0"
    } else if lower.contains("pddl-1.0") {
        "PDDL-1.0"
    } else if lower.contains("public domain") || lower.contains("pd-usgov") {
        "LicenseRef-PD-USGov"
    } else {
        source_id
    };
    let url = match source_id {
        "dwd_cdc" | "brightsky_dwd" => {
            "https://opendata.dwd.de/climate_environment/CDC/Terms_of_use.pdf"
        }
        "noaa_coops" | "ndbc" | "noaa_swpc" => "https://gml.noaa.gov/about/disclaimer.html",
        "intermagnet" => "https://intermagnet.org/data_conditions.html",
        "pegelonline" => "https://www.govdata.de/dl-de/zero-2-0",
        "nasa_pds" => "https://sti.nasa.gov/disclaimers/",
        "gfz_icgem" => "https://doi.org/10.5880/ICGEM.2019.007",
        "aviationweather_metar" => "https://www.weather.gov/disclaimer",
        "opensensemap" => "https://sensebox.de/de/opensensemap.html",
        "emodnet_osmc" => "https://erddap.emodnet-physics.eu/erddap/legal.html",
        "meteoswiss" => {
            "https://www.meteoswiss.admin.ch/services-and-publications/service/open-data.html"
        }
        "meteostat" => "https://meteostat.net/en/",
        "sensor_community" => "https://sensor.community/en/",
        "ogimet_synop" => "https://www.ogimet.com/",
        _ if id == "CC-BY-4.0" => "https://creativecommons.org/licenses/by/4.0/",
        _ if id == "CC-BY-NC-4.0" => "https://creativecommons.org/licenses/by-nc/4.0/",
        _ if id == "LicenseRef-PD-USGov" => {
            "https://www.usgs.gov/information-policies-and-instructions/copyrights-and-credits"
        }
        _ => "https://omegaflow.space/",
    };
    json!({"id": id, "url": url})
}

fn base_satz(
    q: &Query,
    id: &str,
    title: &str,
    now: &str,
    series: Vec<Value>,
    provenance: Value,
    license: Value,
    result_status: &str,
    rows: Vec<Value>,
    counts: Value,
    truncated_reason: Option<&str>,
) -> Value {
    let query_json = q.to_json();
    let qhash = query_hash(q);
    let gate = C_LIGHT * q.uncertainty_s;
    let rho = C_LIGHT * (q.uncertainty_s + q.latency_s);
    json!({
        "id": id,
        "title": title,
        "version": "1",
        "citation": "Omegaflow register ICRS/TDB query; see provenance and license",
        "featureOfInterest": {
            "type": "station_network",
            "name": q.select.join(","),
            "receiver": {
                "body": q.body,
                "center": q.center,
                "position_icrs_m": q.pos,
                "velocity_icrs_m_s": q.vel,
            },
        },
        "frame": q.frame,
        "center": q.center.clone(),
        "timeScale": q.time_scale,
        "resultTime": now,
        "series": series,
        "provenance": provenance,
        "license": license,
        "schema": SCHEMA,
        "query": query_json,
        "queryHash": qhash,
        "resultStatus": result_status,
        "rows": rows,
        "counts": counts,
        "answerMeta": {
            "enclosure_version": ENCLOSURE_VERSION,
            "model_version": MODEL_VERSION,
            "catalog_version": CATALOG_VERSION,
            "ephemeris_version": EPHEMERIS_VERSION,
            "eop_version": EOP_VERSION,
            "lsk_version": LSK_VERSION,
            "rho_m": rho,
            "front_m": gate,
            "pad_terms": [
                {"name": "delta_t_uncertainty_s", "value": q.uncertainty_s},
                {"name": "delta_t_latency_s", "value": q.latency_s},
            ],
            "truncated_reason": truncated_reason,
        },
    })
}

fn pending_series(key: &str, name: &str, t: &str, extra: Option<Value>) -> Value {
    let mut series = json!({
        "observedProperty": {"key": key, "name": name},
        "procedure": "omegaflow-register-icrs-query 1.0",
        "unit": "1",
        "phenomenonTime": {"start": t, "end": t},
        "temporalResolution": null,
        "samples": [{"t": t, "value": null}],
        "resultStatus": "pending",
        "method": "copied",
        "transforms": [],
        "statusOnly": true,
    });
    if let Some(extra) = extra {
        if let Value::Object(map) = extra {
            if let Some(obj) = series.as_object_mut() {
                for (k, v) in map {
                    obj.insert(k, v);
                }
            }
        }
    }
    series
}

fn status_satz(
    q: &Query,
    status: &str,
    reason: &str,
    now: &str,
    access_url: &str,
    checksum: &str,
) -> Value {
    let t = q.t_string();
    let series = vec![pending_series(
        &q.select.join(","),
        &q.select.join(","),
        &t,
        Some(json!({"reason": reason})),
    )];
    let rows = vec![json!({
        "seriesIndex": 0,
        "observedProperty": q.select.join(","),
        "resultStatus": status,
        "reason": reason,
    })];
    let counts = json!({"measured": 0, "pending": 1, "total": 1});
    base_satz(
        q,
        &format!(
            "icrs-query:{}:{}",
            q.select.join(","),
            &query_hash(q)[7..23]
        ),
        &format!("ICRS/TDB query {} ({status})", q.select.join(",")),
        now,
        series,
        json!({
            "accessURL": access_url,
            "checksum": checksum,
            "publisher": "Omegaflow Register",
            "mediaType": "application/json",
            "retrievedAt": now,
            "wasGeneratedBy": "omegaflow-register-icrs-query 1.0",
        }),
        json!({"id": "see-series-attribution", "url": "https://omegaflow.space/"}),
        status,
        rows,
        counts,
        Some(reason),
    )
}

fn fetch_station_weather(
    base: &str,
    lat: f64,
    lon: f64,
    radius_km: f64,
    timeout_s: u64,
) -> Result<(Value, Vec<u8>), QueryError> {
    let sep = if base.contains('?') { '&' } else { '?' };
    let url = format!("{base}{sep}lat={lat:.7}&lon={lon:.7}&radius_km={radius_km:.3}");
    let headers = [(
        "User-Agent".to_string(),
        "omegaflow-register-icrs-query/1.0".to_string(),
    )];
    let bytes = fetch_raw_bytes_headers_with(&url, &headers, RetryPolicy::Transient, timeout_s)
        .ok_or_else(|| {
            service(
                "upstream_unavailable",
                "station-weather sidecar returned no bytes",
            )
        })?;
    let payload: Value = serde_json::from_slice(&bytes).map_err(|e| {
        service(
            "upstream_invalid",
            format!("station-weather payload is not JSON: {e}"),
        )
    })?;
    Ok((payload, bytes))
}

fn build_live_satz(
    q: &Query,
    payload: &Value,
    raw: &[u8],
    lat: f64,
    lon: f64,
    alt_m: f64,
    now: &str,
    sidecar_url: &str,
) -> Value {
    let stations = match payload.get("stations").and_then(Value::as_array).cloned() {
        Some(stations) => stations,
        None => Vec::new(),
    };
    if stations.is_empty() {
        let checksum = format!("sha256:{}", sha256_hex(raw));
        return status_satz(
            q,
            "no_coverage",
            "no station coverage for query hull",
            now,
            sidecar_url,
            &checksum,
        );
    }
    let lsk = match embedded_lsk() {
        Some(lsk) => lsk,
        None => {
            let checksum = format!("sha256:{}", sha256_hex(raw));
            return status_satz(
                q,
                "pending",
                "embedded leap-second table unreadable",
                now,
                sidecar_url,
                &checksum,
            );
        }
    };
    let mut series = Vec::new();
    let mut rows = Vec::new();
    let mut sources: BTreeMap<String, Value> = BTreeMap::new();
    let query_t = q.t_string();
    for station in &stations {
        let station_id = station
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let station_name = station
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(station_id);
        let source = match station.get("source").cloned() {
            Some(source) => source,
            None => Value::Object(Map::new()),
        };
        let source_id = source
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let source_label = source
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or(source_id);
        let attribution = source
            .get("attribution")
            .and_then(Value::as_str)
            .unwrap_or("");
        let license = source_license(source_id, attribution);
        sources.entry(source_id.to_string()).or_insert_with(|| {
            json!({"id": source_id, "label": source_label, "attribution": attribution, "license": license})
        });
        let observed_at = station
            .get("observed_at")
            .and_then(Value::as_str)
            .unwrap_or("");
        let t_tdb = parse_iso_tdb(observed_at, &lsk);
        let t_str = match t_tdb {
            Some(v) => format!("{v:.6}"),
            None => query_t.clone(),
        };
        let values = match station.get("values").and_then(Value::as_array).cloned() {
            Some(values) => values,
            None => Vec::new(),
        };
        let station_meta = json!({
            "id": station_id,
            "name": station_name,
            "lat_deg": station.get("lat"),
            "lon_deg": station.get("lon"),
            "distance_km": station.get("distance_km"),
            "source": source,
            "license": license,
            "observed_at_utc": observed_at,
            "lat_lon_fold": {"body": q.body, "query_lat_deg": lat, "query_lon_deg": lon, "query_alt_m": alt_m},
        });
        for value in &values {
            let key = value
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let label = value.get("label").and_then(Value::as_str).unwrap_or(key);
            let unit = value.get("unit").and_then(Value::as_str).unwrap_or("1");
            let raw_value = value.get("raw").cloned().unwrap_or(Value::Null);
            let quality = value
                .get("quality")
                .and_then(Value::as_str)
                .unwrap_or("missing");
            let val = value.get("value").and_then(Value::as_f64);
            let gap = value
                .get("gap")
                .and_then(Value::as_bool)
                .unwrap_or(val.is_none());
            let is_measured = !gap && val.is_some_and(|v| v.is_finite());
            let status = if is_measured { "measured" } else { "pending" };
            let sample_value = match val {
                Some(v) if is_measured => Value::from(v),
                _ => Value::Null,
            };
            let series_obj = json!({
                "observedProperty": {"key": key, "name": label},
                "procedure": format!("{source_label} / {station_id} (register-station-weather 1.0)"),
                "unit": unit,
                "phenomenonTime": {"start": t_str, "end": t_str},
                "temporalResolution": null,
                "samples": [{
                    "t": t_str,
                    "value": sample_value,
                    "raw": raw_value,
                    "quality": quality,
                    "t_utc": observed_at,
                }],
                "resultStatus": status,
                "method": "copied",
                "transforms": [],
                "station": station_meta,
                "source": {"id": source_id, "label": source_label, "attribution": attribution, "license": license},
            });
            let idx = series.len();
            series.push(series_obj);
            rows.push(json!({
                "seriesIndex": idx,
                "observedProperty": key,
                "stationId": station_id,
                "resultStatus": status,
                "reason": if is_measured { Value::Null } else { Value::String("not reported".to_string()) },
            }));
        }
    }
    if series.is_empty() {
        let checksum = format!("sha256:{}", sha256_hex(raw));
        return status_satz(
            q,
            "no_coverage",
            "station payload carried no series",
            now,
            sidecar_url,
            &checksum,
        );
    }
    let mut truncated_reason = None;
    if let Some(max) = q.max_series {
        if series.len() > max {
            series.truncate(max);
            rows.truncate(max);
            truncated_reason = Some("max_series");
        }
    }
    let measured = rows
        .iter()
        .filter(|r| r.get("resultStatus").and_then(Value::as_str) == Some("measured"))
        .count();
    let pending = rows.len().saturating_sub(measured);
    let result_status = if truncated_reason.is_some() {
        "truncated"
    } else if measured > 0 && pending > 0 {
        "mixed"
    } else if measured > 0 {
        "measured"
    } else {
        "pending"
    };
    let checksum = format!("sha256:{}", sha256_hex(raw));
    let license = if sources.len() == 1 {
        match sources
            .values()
            .next()
            .and_then(|s| s.get("license"))
            .cloned()
        {
            Some(value) => value,
            None => json!({"id": "see-series-attribution", "url": "https://omegaflow.space/"}),
        }
    } else {
        json!({"id": "see-series-source-attribution", "url": "https://omegaflow.space/"})
    };
    let counts = json!({
        "measured": measured,
        "pending": pending,
        "total": rows.len(),
        "stations": stations.len(),
        "sources": sources.len(),
    });
    base_satz(
        q,
        &format!("icrs-query:station_weather:{}", &query_hash(q)[7..23]),
        &format!("ICRS/TDB query station_weather at {now}"),
        now,
        series,
        json!({
            "accessURL": sidecar_url,
            "checksum": checksum,
            "publisher": "Omegaflow Register",
            "mediaType": "application/json",
            "retrievedAt": now,
            "wasGeneratedBy": "omegaflow-register-icrs-query 1.0",
            "wasDerivedFrom": sidecar_url,
            "sources": sources.values().cloned().collect::<Vec<_>>(),
        }),
        license,
        result_status,
        rows,
        counts,
        truncated_reason,
    )
}

fn fetch_json_url(url: &str, timeout_s: u64) -> Result<(Value, Vec<u8>), QueryError> {
    let headers = [(
        "User-Agent".to_string(),
        "omegaflow-register-icrs-query/1.0".to_string(),
    )];
    let bytes = fetch_raw_bytes_headers_with(url, &headers, RetryPolicy::Transient, timeout_s)
        .ok_or_else(|| service("upstream_unavailable", "upstream returned no bytes"))?;
    let payload: Value = serde_json::from_slice(&bytes).map_err(|e| {
        service(
            "upstream_invalid",
            format!("upstream payload is not JSON: {e}"),
        )
    })?;
    Ok((payload, bytes))
}

fn fetch_bytes_url(url: &str, timeout_s: u64) -> Result<Vec<u8>, QueryError> {
    let headers = [(
        "User-Agent".to_string(),
        "omegaflow-register-icrs-query/1.0".to_string(),
    )];
    fetch_raw_bytes_headers_with(url, &headers, RetryPolicy::Transient, timeout_s)
        .ok_or_else(|| service("upstream_unavailable", "upstream returned no bytes"))
}

fn parse_iso_offset_unix(s: &str) -> Option<i64> {
    let t = s.trim();
    let (main, off_secs) = if let Some(rest) = t.strip_suffix('Z').or_else(|| t.strip_suffix('z')) {
        (rest, 0i64)
    } else if let Some(pos) = t.rfind(|c| c == '+' || c == '-')
        && pos >= 10
    {
        let off = &t[pos + 1..];
        let (oh, om) = off.split_once(':')?;
        let oh: i64 = oh.parse().ok()?;
        let om: i64 = om.parse().ok()?;
        let sign = if t.as_bytes().get(pos) == Some(&b'+') {
            1
        } else {
            -1
        };
        (&t[..pos], sign * (oh * 3600 + om * 60))
    } else {
        (t, 0i64)
    };
    let (date, time) = main.split_once('T').or_else(|| main.split_once(' '))?;
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let mo: i64 = dp.next()?.parse().ok()?;
    let d: i64 = dp.next()?.parse().ok()?;
    let mut tp = time.split(':');
    let hh: i64 = tp.next()?.parse().ok()?;
    let mi: i64 = tp.next().unwrap_or("0").parse().ok()?;
    let ss_part = tp.next().unwrap_or("0");
    let ss: i64 = ss_part.split('.').next()?.parse().ok()?;
    let days = omegaflow::archivar::lsk::days_from_civil(y, mo, d)?;
    Some(days * 86400 + hh * 3600 + mi * 60 + ss - off_secs)
}

fn utc_iso_for_unix(unix: i64) -> String {
    match iso_from_unix(unix) {
        Some(value) => value,
        None => "absent".to_string(),
    }
}

fn field_source(id: &str, label: &str, attribution: &str) -> Value {
    let license = source_license(id, attribution);
    json!({"id": id, "label": label, "attribution": attribution, "license": license})
}

fn live_series(
    (key, label, unit, t_tdb, t_utc, value, raw, quality, method, transforms): (
        &str,
        &str,
        &str,
        &str,
        &str,
        Option<f64>,
        Option<String>,
        &str,
        &str,
        Vec<Value>,
    ),
    (station, source, extra): (&Value, &Value, Option<Value>),
) -> Value {
    let measured = value.is_some_and(|v| v.is_finite());
    let sample_value = if let Some(v) = value
        && v.is_finite()
    {
        Value::from(v)
    } else {
        Value::Null
    };
    let raw_value = if measured {
        raw.map(Value::String).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let series_quality = if measured { quality } else { "missing" };
    let mut obj = json!({
        "observedProperty": {"key": key, "name": label},
        "procedure": "omegaflow-register-icrs-query 1.0",
        "unit": unit,
        "phenomenonTime": {"start": t_tdb, "end": t_tdb},
        "temporalResolution": null,
        "samples": [{"t": t_tdb, "value": sample_value, "raw": raw_value, "quality": series_quality, "t_utc": t_utc}],
        "resultStatus": if measured { "measured" } else { "pending" },
        "method": method,
        "transforms": transforms,
        "station": station,
        "source": source,
    });
    if let Some(Value::Object(map)) = extra {
        if let Some(target) = obj.as_object_mut() {
            for (k, v) in map {
                target.insert(k, v);
            }
        }
    }
    obj
}

fn field_row(
    series_index: usize,
    key: &str,
    station_id: &str,
    measured: bool,
    reason: Option<&str>,
) -> Value {
    json!({
        "seriesIndex": series_index,
        "observedProperty": key,
        "stationId": station_id,
        "resultStatus": if measured { "measured" } else { "pending" },
        "reason": reason,
    })
}

fn assemble_field_satz(
    (q, id_suffix, title, now): (&Query, &str, &str, &str),
    (mut series, mut rows): (Vec<Value>, Vec<Value>),
    (sources, raw, access_url, extra_provenance): (&BTreeMap<String, Value>, &[u8], &str, Value),
) -> Value {
    let mut truncated_reason = None;
    if let Some(max) = q.max_series {
        if series.len() > max {
            series.truncate(max);
            rows.truncate(max);
            truncated_reason = Some("max_series");
        }
    }
    let measured = rows
        .iter()
        .filter(|r| r.get("resultStatus").and_then(Value::as_str) == Some("measured"))
        .count();
    let pending = rows.len().saturating_sub(measured);
    let result_status = if truncated_reason.is_some() {
        "truncated"
    } else if measured > 0 && pending > 0 {
        "mixed"
    } else if measured > 0 {
        "measured"
    } else {
        "pending"
    };
    let checksum = format!("sha256:{}", sha256_hex(raw));
    let license = if sources.len() == 1 {
        match sources
            .values()
            .next()
            .and_then(|s| s.get("license"))
            .cloned()
        {
            Some(value) => value,
            None => json!({"id": "see-series-attribution", "url": "https://omegaflow.space/"}),
        }
    } else {
        json!({"id": "see-series-source-attribution", "url": "https://omegaflow.space/"})
    };
    let counts = json!({
        "measured": measured,
        "pending": pending,
        "total": rows.len(),
        "sources": sources.len(),
    });
    let mut provenance = json!({
        "accessURL": access_url,
        "checksum": checksum,
        "publisher": "Omegaflow Register",
        "mediaType": "application/json",
        "retrievedAt": now,
        "wasGeneratedBy": "omegaflow-register-icrs-query 1.0",
        "wasDerivedFrom": access_url,
        "sources": sources.values().cloned().collect::<Vec<_>>(),
    });
    if let (Some(p), Some(extra)) = (provenance.as_object_mut(), extra_provenance.as_object()) {
        for (k, v) in extra {
            p.insert(k.clone(), v.clone());
        }
    }
    base_satz(
        q,
        &format!("icrs-query:{id_suffix}:{}", &query_hash(q)[7..23]),
        title,
        now,
        series,
        provenance,
        license,
        result_status,
        rows,
        counts,
        truncated_reason,
    )
}

fn hapi_fill(v: Option<f64>) -> Option<f64> {
    v.filter(|n| n.is_finite() && (*n - 99999.0).abs() > 1e-6)
}

fn magnetic_satz_from_hapi(
    q: &Query,
    payload: &Value,
    raw: &[u8],
    now: &str,
    access_url: &str,
) -> Value {
    let Some(lsk) = embedded_lsk() else {
        return status_satz(
            q,
            "pending",
            "embedded leap-second table unreadable",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let Some(target) = lsk.tdb_to_unix(q.t) else {
        return status_satz(
            q,
            "pending",
            "query time lies outside the leap-second table",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let Some(rows_in) = payload.get("data").and_then(Value::as_array) else {
        return status_satz(
            q,
            "no_coverage",
            "INTERMAGNET HAPI response carries no data[]",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let mut best: Option<(f64, &Value)> = None;
    for row in rows_in {
        let Some(arr) = row.as_array() else { continue };
        let Some(t_utc) = arr.first().and_then(Value::as_str) else {
            continue;
        };
        let Some(unix) = parse_iso_offset_unix(t_utc) else {
            continue;
        };
        let diff = (target - unix as f64).abs();
        if best.as_ref().is_none_or(|(d, _)| diff < *d) {
            best = Some((diff, row));
        }
    }
    let Some((_, row)) = best else {
        return status_satz(
            q,
            "no_coverage",
            "no INTERMAGNET sample in query window",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let Some(arr) = row.as_array().cloned() else {
        return status_satz(
            q,
            "no_coverage",
            "INTERMAGNET sample is not an array",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let t_raw = arr.first().and_then(Value::as_str).unwrap_or("");
    let t_unix = parse_iso_offset_unix(t_raw);
    let t_utc = match t_unix {
        Some(value) => utc_iso_for_unix(value),
        None => format!("{}Z", t_raw.trim_end_matches('Z')),
    };
    let t_tdb = parse_iso_tdb(&t_utc, &lsk).as_tdb_string(q);
    let source = field_source(
        "intermagnet",
        "INTERMAGNET / BGS GIN",
        "INTERMAGNET data via BGS GIN · CC-BY-NC-4.0",
    );
    let station = json!({
        "id": "iaga:sod",
        "name": "SOD (Sodankyl\u{e4}, INTERMAGNET)",
        "lat_deg": 67.37,
        "lon_deg": 26.63,
        "distance_km": null,
        "source": source,
        "license": source["license"],
        "observed_at_utc": t_utc,
        "observatory": "sod",
        "dataset": "sod/best-avail/PT1M/xyzf",
    });
    let vector = arr.get(1).and_then(Value::as_array);
    let x = hapi_fill(vector.and_then(|v| v.first()).and_then(Value::as_f64));
    let y = hapi_fill(vector.and_then(|v| v.get(1)).and_then(Value::as_f64));
    let z = hapi_fill(vector.and_then(|v| v.get(2)).and_then(Value::as_f64));
    let f = hapi_fill(arr.get(2).and_then(Value::as_f64));
    let entries = [
        ("x", "Magnetic field X", "nT", x),
        ("y", "Magnetic field Y", "nT", y),
        ("z", "Magnetic field Z", "nT", z),
        ("f", "Magnetic field magnitude F", "nT", f),
    ];
    let mut series = Vec::new();
    let mut rows = Vec::new();
    let mut sources = BTreeMap::new();
    sources.insert("intermagnet".to_string(), source.clone());
    for (key, label, unit, value) in entries {
        let raw_value = value.map(|v| format!("{v}")).or_else(|| {
            if key == "f" {
                arr.get(2).and_then(Value::as_f64).map(|v| format!("{v}"))
            } else {
                None
            }
        });
        let measured = value.is_some();
        let idx = series.len();
        series.push(live_series(
            (
                key,
                label,
                unit,
                &t_tdb,
                &t_utc,
                value,
                raw_value,
                "ok",
                "copied",
                Vec::new(),
            ),
            (&station, &source, None),
        ));
        rows.push(field_row(
            idx,
            key,
            "iaga:sod",
            measured,
            if measured {
                None
            } else if key == "f" {
                Some("fill value")
            } else {
                Some("not reported")
            },
        ));
    }
    let _ = t_unix;
    assemble_field_satz(
        (
            q,
            "ground_magnetic_field",
            &format!("ICRS/TDB query ground_magnetic_field at {now}"),
            now,
        ),
        (series, rows),
        (&sources, raw, access_url, json!({})),
    )
}

fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    6371.0088 * 2.0 * a.sqrt().atan2((1.0 - a).sqrt())
}

fn pegel_satz_from_readings(
    q: &Query,
    lat: f64,
    lon: f64,
    radius_km: f64,
    readings: &[(Value, Option<Value>, Option<Value>)],
    raw: &[u8],
    now: &str,
    access_url: &str,
) -> Value {
    if readings.is_empty() {
        return status_satz(
            q,
            "no_coverage",
            "no PEGELONLINE station coverage for query hull",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    }
    let source = field_source(
        "pegelonline",
        "PEGELONLINE / WSV",
        "PEGELONLINE / WSV · DL-DE-ZERO-2.0",
    );
    let lsk = embedded_lsk();
    let mut series = Vec::new();
    let mut rows = Vec::new();
    let mut sources = BTreeMap::new();
    sources.insert("pegelonline".to_string(), source.clone());
    for (station_doc, unit_doc, current) in readings {
        let uuid = station_doc
            .get("uuid")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let name = station_doc
            .get("longname")
            .or_else(|| station_doc.get("shortname"))
            .and_then(Value::as_str)
            .unwrap_or(uuid);
        let st_lat = station_doc
            .get("latitude")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let st_lon = station_doc
            .get("longitude")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let distance = match (st_lat, st_lon) {
            (Some(lat_s), Some(lon_s)) => Some(haversine_km(lat, lon, lat_s, lon_s)),
            _ => None,
        };
        let unit = unit_doc
            .as_ref()
            .and_then(|u| u.get("unit"))
            .and_then(Value::as_str);
        let mut value_out = None;
        let mut raw_out = None;
        let mut method = "copied";
        let mut transforms = Vec::new();
        let mut t_utc = now.to_string();
        let mut reason = "not reported";
        if let Some(cur) = current {
            let ts = cur.get("timestamp").and_then(Value::as_str).unwrap_or("");
            if let Some(unix) = parse_iso_offset_unix(ts) {
                t_utc = utc_iso_for_unix(unix);
            }
            let raw_value = cur
                .get("value")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite());
            let raw_token = cur.get("value").map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            });
            match (unit, raw_value) {
                (Some("cm"), Some(v)) => {
                    value_out = Some(v / 100.0);
                    raw_out = raw_token;
                    method = "converted";
                    transforms.push(
                        json!({"op": "unit_conversion", "from": "cm", "to": "m", "factor": 0.01}),
                    );
                }
                (Some("m"), Some(v)) => {
                    value_out = Some(v);
                    raw_out = raw_token;
                }
                (Some(_), None) => {
                    reason = "not reported";
                }
                (None, _) => {
                    reason = "unit descriptor absent";
                }
                (Some(_), Some(_)) => {
                    reason = "unit not convertible to m";
                }
            }
        } else {
            reason = "timeseries does not exist";
        }
        let t_tdb = lsk
            .as_ref()
            .and_then(|l| parse_iso_tdb(&t_utc, l))
            .as_tdb_string(q);
        let measured = value_out.is_some();
        let idx = series.len();
        let station = json!({
            "id": format!("pegelonline:{uuid}"),
            "name": name,
            "lat_deg": st_lat,
            "lon_deg": st_lon,
            "distance_km": distance,
            "source": source,
            "license": source["license"],
            "observed_at_utc": t_utc,
            "station_uuid": uuid,
            "query_lat_deg": lat,
            "query_lon_deg": lon,
            "radius_km": radius_km,
            "unit_source": unit,
        });
        series.push(live_series(
            (
                "water_level",
                "Water level",
                "m",
                &t_tdb,
                &t_utc,
                value_out,
                raw_out,
                "ok",
                method,
                transforms,
            ),
            (&station, &source, None),
        ));
        rows.push(field_row(
            idx,
            "water_level",
            &format!("pegelonline:{uuid}"),
            measured,
            if measured { None } else { Some(reason) },
        ));
    }
    assemble_field_satz(
        (
            q,
            "water_level",
            &format!("ICRS/TDB query water_level at {now}"),
            now,
        ),
        (series, rows),
        (&sources, raw, access_url, json!({})),
    )
}

fn nearest_swpc_row<'a>(
    payload: &'a Value,
    target: Option<f64>,
    max_diff_s: f64,
) -> Option<(f64, i64, &'a Value)> {
    let Some(arr) = payload.as_array() else {
        return None;
    };
    let target = target?;
    let mut best: Option<(f64, i64, &Value)> = None;
    for row in arr {
        if row.get("active").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(ts) = row.get("time_tag").and_then(Value::as_str) else {
            continue;
        };
        let Some(unix) = parse_iso_offset_unix(ts) else {
            continue;
        };
        let diff = (target - unix as f64).abs();
        if diff > max_diff_s {
            continue;
        }
        if best.as_ref().is_none_or(|(d, _, _)| diff < *d) {
            best = Some((diff, unix, row));
        }
    }
    best
}

fn append_solar_wind_rows(
    q: &Query,
    wind_row: &Value,
    mag_row: Option<&Value>,
    now: &str,
    source: &Value,
    station: &Value,
    series: &mut Vec<Value>,
    rows: &mut Vec<Value>,
) {
    let Some(lsk) = embedded_lsk() else { return };
    let ts = wind_row
        .get("time_tag")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(unix) = parse_iso_offset_unix(ts) else {
        return;
    };
    let t_utc = utc_iso_for_unix(unix);
    let t_tdb = parse_iso_tdb(&t_utc, &lsk).as_tdb_string(q);
    let wind_entries = [
        ("proton_speed", "Solar wind proton speed", "km/s"),
        ("proton_density", "Solar wind proton density", "1/cm3"),
        ("proton_temperature", "Solar wind proton temperature", "K"),
    ];
    let station_id = station
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("noaa_swpc:rtsw");
    for (key, label, unit) in wind_entries {
        let value = wind_row
            .get(key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite());
        let raw = wind_row
            .get(key)
            .and_then(Value::as_f64)
            .map(|v| format!("{v}"));
        let idx = series.len();
        series.push(live_series(
            (
                key,
                label,
                unit,
                &t_tdb,
                &t_utc,
                value,
                raw,
                "ok",
                "copied",
                Vec::new(),
            ),
            (station, source, None),
        ));
        rows.push(field_row(
            idx,
            key,
            station_id,
            value.is_some(),
            if value.is_some() {
                None
            } else {
                Some("not reported")
            },
        ));
    }
    if let Some(mag) = mag_row {
        let mag_ts = mag.get("time_tag").and_then(Value::as_str).unwrap_or(ts);
        let mag_unix = parse_iso_offset_unix(mag_ts).unwrap_or(unix);
        let mag_t_utc = utc_iso_for_unix(mag_unix);
        let mag_t_tdb = parse_iso_tdb(&mag_t_utc, &lsk).as_tdb_string(q);
        for (key, label) in [("bt", "IMF total field Bt"), ("bz_gsm", "IMF Bz GSM")] {
            let value = mag
                .get(key)
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite());
            let raw = mag.get(key).and_then(Value::as_f64).map(|v| format!("{v}"));
            let idx = series.len();
            series.push(live_series(
                (
                    key,
                    label,
                    "nT",
                    &mag_t_tdb,
                    &mag_t_utc,
                    value,
                    raw,
                    "ok",
                    "copied",
                    Vec::new(),
                ),
                (station, source, None),
            ));
            rows.push(field_row(
                idx,
                key,
                station_id,
                value.is_some(),
                if value.is_some() {
                    None
                } else {
                    Some("not reported")
                },
            ));
        }
    }
    let _ = now;
}

fn solar_wind_satz_from_payloads(
    q: &Query,
    wind: &Value,
    mag: &Value,
    raw: &[u8],
    now: &str,
    access_url: &str,
    include_gap_probe: bool,
) -> Value {
    let Some(lsk) = embedded_lsk() else {
        return status_satz(
            q,
            "pending",
            "embedded leap-second table unreadable",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let target = lsk.tdb_to_unix(q.t);
    let Some((_, _, wind_row)) = nearest_swpc_row(wind, target, 3600.0) else {
        return status_satz(
            q,
            "no_coverage",
            "no SWPC solar wind sample at query time",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let mag_row = nearest_swpc_row(mag, target, 3600.0).map(|(_, _, row)| row);
    let source = field_source(
        "noaa_swpc",
        "NOAA SWPC DSCOVR/ACE real-time solar wind",
        "NOAA SWPC · PD-USGov",
    );
    let station = json!({
        "id": "noaa_swpc:rtsw",
        "name": "NOAA SWPC real-time solar wind (L1)",
        "lat_deg": null,
        "lon_deg": null,
        "distance_km": null,
        "source": source,
        "license": source["license"],
        "frame": "earth_l1",
        "observed_at_utc": wind_row.get("time_tag").cloned().unwrap_or(Value::Null),
    });
    let mut series = Vec::new();
    let mut rows = Vec::new();
    let mut sources = BTreeMap::new();
    sources.insert("noaa_swpc".to_string(), source.clone());
    append_solar_wind_rows(
        q,
        wind_row,
        mag_row,
        now,
        &source,
        &station,
        &mut series,
        &mut rows,
    );
    if include_gap_probe {
        if let Some(arr) = wind.as_array() {
            if let Some(null_row) = arr.iter().find(|row| {
                row.get("active").and_then(Value::as_bool) == Some(true)
                    && row.get("proton_speed").and_then(Value::as_f64).is_none()
                    && row.get("time_tag").and_then(Value::as_str).is_some()
            }) {
                let mut gap_series = Vec::new();
                let mut gap_rows = Vec::new();
                append_solar_wind_rows(
                    q,
                    null_row,
                    None,
                    now,
                    &source,
                    &station,
                    &mut gap_series,
                    &mut gap_rows,
                );
                let offset = series.len();
                for (i, mut row) in gap_rows.into_iter().enumerate() {
                    if let Some(obj) = row.as_object_mut() {
                        obj.insert("seriesIndex".to_string(), json!(offset + i));
                    }
                    rows.push(row);
                }
                series.extend(gap_series);
            }
        }
    }
    assemble_field_satz(
        (
            q,
            "solar_wind",
            &format!("ICRS/TDB query solar_wind at {now}"),
            now,
        ),
        (series, rows),
        (&sources, raw, access_url, json!({})),
    )
}

fn append_kp_rows(
    q: &Query,
    kp_row: &Value,
    source: &Value,
    station: &Value,
    series: &mut Vec<Value>,
    rows: &mut Vec<Value>,
) {
    let Some(lsk) = embedded_lsk() else { return };
    let ts = kp_row.get("time_tag").and_then(Value::as_str).unwrap_or("");
    let Some(unix) = parse_iso_offset_unix(ts) else {
        return;
    };
    let t_utc = utc_iso_for_unix(unix);
    let t_tdb = parse_iso_tdb(&t_utc, &lsk).as_tdb_string(q);
    let value = kp_row
        .get("Kp")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite());
    let raw = kp_row
        .get("Kp")
        .and_then(Value::as_f64)
        .map(|v| format!("{v}"));
    let station_id = station
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("noaa_swpc:kp");
    let idx = series.len();
    series.push(live_series(
        (
            "kp_index",
            "Planetary K-index",
            "1",
            &t_tdb,
            &t_utc,
            value,
            raw,
            "ok",
            "copied",
            Vec::new(),
        ),
        (
            station,
            source,
            Some(json!({"referenceModel": "Kp (NOAA SWPC 3-hour planetary index)"})),
        ),
    ));
    rows.push(field_row(
        idx,
        "kp_index",
        station_id,
        value.is_some(),
        if value.is_some() {
            None
        } else {
            Some("not reported")
        },
    ));
}

fn kp_satz_from_payload(
    q: &Query,
    payload: &Value,
    raw: &[u8],
    now: &str,
    access_url: &str,
    include_previous: bool,
) -> Value {
    let Some(lsk) = embedded_lsk() else {
        return status_satz(
            q,
            "pending",
            "embedded leap-second table unreadable",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let target = lsk.tdb_to_unix(q.t);
    let Some(arr) = payload.as_array() else {
        return status_satz(
            q,
            "no_coverage",
            "SWPC Kp response carries no array",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let source = field_source(
        "noaa_swpc",
        "NOAA SWPC planetary K-index",
        "NOAA SWPC · PD-USGov",
    );
    let station = json!({
        "id": "noaa_swpc:kp",
        "name": "NOAA SWPC planetary K-index (3-hour)",
        "lat_deg": null,
        "lon_deg": null,
        "distance_km": null,
        "source": source,
        "license": source["license"],
        "frame": "earth_geomagnetic",
        "observed_at_utc": null,
    });
    let Some(target_unix) = target else {
        return status_satz(
            q,
            "pending",
            "query time is outside the embedded leap-second table",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let mut candidates: Vec<(f64, i64, &Value)> = Vec::new();
    for row in arr {
        if let Some(unix) = row
            .get("time_tag")
            .and_then(Value::as_str)
            .and_then(parse_iso_offset_unix)
        {
            let diff = (target_unix - unix as f64).abs();
            if diff <= 6.0 * 3600.0 {
                candidates.push((diff, unix, row));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    if candidates.is_empty() {
        return status_satz(
            q,
            "no_coverage",
            "no SWPC Kp sample within 6 hours of query time",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    }
    let mut series = Vec::new();
    let mut rows = Vec::new();
    let mut sources = BTreeMap::new();
    sources.insert("noaa_swpc".to_string(), source.clone());
    let (_, _, nearest) = candidates[0];
    append_kp_rows(q, nearest, &source, &station, &mut series, &mut rows);
    if include_previous {
        let mut prev = candidates
            .iter()
            .filter(|(_, u, _)| *u < candidates[0].1)
            .collect::<Vec<_>>();
        prev.sort_by(|a, b| b.1.cmp(&a.1));
        if let Some((_, _, row)) = prev.first() {
            append_kp_rows(q, row, &source, &station, &mut series, &mut rows);
        }
    }
    assemble_field_satz(
        (
            q,
            "kp_index",
            &format!("ICRS/TDB query kp_index at {now}"),
            now,
        ),
        (series, rows),
        (&sources, raw, access_url, json!({})),
    )
}

fn mars_body_fixed_lat_lon(q: &Query) -> Option<(f64, f64)> {
    let [x, y, z] = q.pos;
    if !(x.is_finite() && y.is_finite() && z.is_finite()) {
        return None;
    }
    let r = (x * x + y * y + z * z).sqrt();
    if !r.is_finite() || r <= 0.0 {
        return None;
    }
    let lat = (z / r).clamp(-1.0, 1.0).asin().to_degrees();
    let lon = y.atan2(x).to_degrees().rem_euclid(360.0);
    Some((lat, lon))
}

fn planetary_satz_from_megdr(q: &Query, raw: &[u8], now: &str, access_url: &str) -> Value {
    let source = field_source(
        "nasa_pds",
        "NASA PDS Geosciences / MGS MOLA MEGDR",
        "NASA PDS MGS MOLA MEGDR · PD-USGov",
    );
    let Some((lat, lon)) = mars_body_fixed_lat_lon(q) else {
        return status_satz(
            q,
            "pending",
            "worldline position does not map to Mars body-fixed coordinates",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    };
    let lines = 720usize;
    let samples = 1440usize;
    let line = ((360.5 - lat * 4.0).floor() as isize).clamp(0, lines as isize - 1) as usize;
    let sample = ((0.5 + lon * 4.0).floor() as isize).clamp(0, samples as isize - 1) as usize;
    let offset = (line * samples + sample) * 2;
    if raw.len() < offset + 2 {
        return status_satz(
            q,
            "pending",
            "MOLA MEGDR image shorter than declared grid",
            now,
            access_url,
            &format!("sha256:{}", sha256_hex(raw)),
        );
    }
    let raw_i16 = i16::from_be_bytes([raw[offset], raw[offset + 1]]);
    let value = if raw_i16 == i16::MIN {
        None
    } else {
        Some(raw_i16 as f64)
    };
    let lsk = embedded_lsk();
    let t_tdb = lsk
        .as_ref()
        .and_then(|l| parse_iso_tdb(now, l))
        .as_tdb_string(q);
    let station = json!({
        "id": "pds:mgs:mola:megt90n000cb",
        "name": "Mars MOLA MEGDR topography (4 ppd)",
        "lat_deg": lat,
        "lon_deg": lon,
        "distance_km": null,
        "source": source,
        "license": source["license"],
        "observed_at_utc": now,
        "body": planetary_surface_body_or_absent(),
        "productId": "MGS-M-MOLA-5-MEGDR-L3-V1.0/MEGT90N000CB.IMG",
        "coordinateSystem": "IAU2000 planetocentric body-fixed",
        "dataSetId": "MGS-M-MOLA-5-MEGDR-L3-V1.0",
        "gridCell": {"line": line + 1, "sample": sample + 1, "lines": lines, "samples": samples},
        "coverage": {"start": "1997-09-15T19:10:00.000", "stop": "2001-06-30T11:10:40.000"},
    });
    let series = vec![live_series(
        (
            "planetary_surface",
            "Mars surface topography (MOLA MEGDR)",
            "m",
            &t_tdb,
            now,
            value,
            Some(raw_i16.to_string()),
            "published_grid",
            "copied",
            Vec::new(),
        ),
        (
            &station,
            &source,
            Some(json!({
                "body": planetary_surface_body_or_absent(),
                "productId": "MGS-M-MOLA-5-MEGDR-L3-V1.0/MEGT90N000CB.IMG",
                "referenceSurface": "Mars areoid (IAU2000)",
                "coordinateSystem": "IAU2000 planetocentric body-fixed",
            })),
        ),
    )];
    let measured = value.is_some();
    let rows = vec![field_row(
        0,
        "planetary_surface",
        "pds:mgs:mola:megt90n000cb",
        measured,
        if measured {
            None
        } else {
            Some("MOLA grid missing constant")
        },
    )];
    let mut sources = BTreeMap::new();
    sources.insert("nasa_pds".to_string(), source);
    assemble_field_satz(
        (
            q,
            "planetary_surface",
            &format!("ICRS/TDB query planetary_surface at {now}"),
            now,
        ),
        (series, rows),
        (
            &sources,
            raw,
            access_url,
            json!({"productId": "MGS-M-MOLA-5-MEGDR-L3-V1.0/MEGT90N000CB.IMG"}),
        ),
    )
}

fn gravity_geoid_satz_from_egm96(
    q: &Query,
    field: &str,
    raw: &[u8],
    now: &str,
    access_url: &str,
) -> Result<Value, QueryError> {
    let (lat, lon, _alt_m) = receiver_geodetic(q)?;
    let source = field_source(
        "gfz_icgem",
        "GFZ ICGEM EGM96",
        "GFZ ICGEM EGM96 · CC-BY-4.0",
    );
    let model_meta = json!({
        "name": "EGM96",
        "degree": 360,
        "url": EGM96_URL,
        "license": source["license"],
        "syntax": "ICGEM gfc",
    });
    let value = if field == "geoid" {
        let text = String::from_utf8_lossy(raw);
        let Some(model) = GeoidModel::parse(&text, 360) else {
            return Err(service(
                "upstream_invalid",
                "EGM96 gfc model could not be parsed",
            ));
        };
        model.geoid_m(lat, lon).filter(|v| v.is_finite())
    } else {
        let Some(model) = GfcModel::from_bytes(raw) else {
            return Err(service(
                "upstream_invalid",
                "EGM96 gfc model could not be parsed",
            ));
        };
        let phi = lat.to_radians();
        let psi = ((1.0 - WGS84_F).powi(2) * phi.tan()).atan();
        let colat = 90.0 - psi.to_degrees();
        let radius = exact_radius(lat);
        let acc = model.acceleration_analytic(radius, colat, lon);
        acc.and_then(|a| {
            let lam = lon.to_radians();
            let x = radius * psi.cos() * lam.cos();
            let y = radius * psi.cos() * lam.sin();
            let w2 = WGS84_OMEGA * WGS84_OMEGA;
            let total = [a[0] + w2 * x, a[1] + w2 * y, a[2]];
            let mag = (total[0] * total[0] + total[1] * total[1] + total[2] * total[2]).sqrt();
            mag.is_finite().then_some(mag)
        })
    };
    let lsk = embedded_lsk();
    let t_tdb = lsk
        .as_ref()
        .and_then(|l| parse_iso_tdb(now, l))
        .as_tdb_string(q);
    let key = field;
    let (label, unit) = if field == "geoid" {
        ("Geoid height (EGM96)", "m")
    } else {
        ("Gravity acceleration (EGM96)", "m/s2")
    };
    let station = json!({
        "id": format!("icgem:EGM96:{lat:.5}:{lon:.5}"),
        "name": format!("EGM96 {} at geodetic query point", if field == "geoid" {"geoid height"} else {"gravity acceleration"}),
        "lat_deg": lat,
        "lon_deg": lon,
        "distance_km": 0.0,
        "source": source,
        "license": source["license"],
        "observed_at_utc": now,
        "referenceModel": "EGM96",
        "model": model_meta.clone(),
    });
    let series = vec![live_series(
        (
            key,
            label,
            unit,
            &t_tdb,
            now,
            value,
            value.map(|v| format!("{v}")),
            "model_evaluated",
            "evaluated",
            Vec::new(),
        ),
        (
            &station,
            &source,
            Some(json!({"referenceModel": "EGM96", "model": model_meta.clone()})),
        ),
    )];
    let measured = value.is_some();
    let rows = vec![field_row(
        0,
        key,
        &format!("icgem:EGM96:{lat:.5}:{lon:.5}"),
        measured,
        if measured {
            None
        } else {
            Some("model evaluation absent")
        },
    )];
    let mut sources = BTreeMap::new();
    sources.insert("gfz_icgem".to_string(), source);
    Ok(assemble_field_satz(
        (q, field, &format!("ICRS/TDB query {field} at {now}"), now),
        (series, rows),
        (&sources, raw, access_url, json!({"model": model_meta})),
    ))
}

fn fixture_field_query(field: &str, t: f64, body: &str, pos: [f64; 3]) -> Query {
    let text = json!({
        "frame": "ICRS",
        "timeScale": "TDB",
        "t": t,
        "mode": "time_slice",
        "worldline": {
            "kind": "point",
            "frame": "ICRS",
            "body": body,
            "center": body,
            "position_m": pos,
            "velocity_m_s": [0.0, 0.0, 0.0],
        },
        "delta_t": {"latency_s": 0.0, "uncertainty_s": 1.0},
        "aperture": {"extent_m": 1000.0},
        "select": [field],
        "limit": {"max_series": 500, "max_cells": null, "cursor": null},
    })
    .to_string();
    parse_query_text(&text).expect("field fixture query is valid")
}

fn live_magnetic(q: &Query, cfg: &Config, now: &str) -> Result<Value, QueryError> {
    let lsk = embedded_lsk()
        .ok_or_else(|| service("lsk_absent", "embedded leap-second table unreadable"))?;
    let unix = lsk.tdb_to_unix(q.t).ok_or_else(|| {
        unprocessable(
            "time_outside_lsk",
            "t is outside the embedded leap-second table",
        )
    })?;
    let base = cfg.magnetic_url.as_deref().unwrap_or(INTERMAGNET_HAPI_BASE);
    let info_url = match base.split_once("/hapi/data?id=") {
        Some((host, id)) => format!("{host}/hapi/info?id={id}"),
        None => base.replace("/hapi/data", "/hapi/info"),
    };
    let target_unix = unix.floor() as i64;
    let mut window_end = target_unix;
    if let Ok((info, _)) = fetch_json_url(&info_url, cfg.timeout_s) {
        if let Some(stop_unix) = info
            .get("stopDate")
            .and_then(Value::as_str)
            .and_then(parse_iso_offset_unix)
            && target_unix > stop_unix
        {
            window_end = stop_unix;
        }
    }
    let window_start = window_end - 600;
    let start = iso_from_unix(window_start)
        .ok_or_else(|| unprocessable("time_outside_lsk", "start time outside UTC range"))?;
    let stop = iso_from_unix(window_end)
        .ok_or_else(|| unprocessable("time_outside_lsk", "stop time outside UTC range"))?;
    let url = format!("{base}&start={start}&stop={stop}&format=json");
    let (payload, raw) = fetch_json_url(&url, cfg.timeout_s)?;
    Ok(magnetic_satz_from_hapi(q, &payload, &raw, now, &url))
}

fn live_water_level(q: &Query, cfg: &Config, now: &str) -> Result<Value, QueryError> {
    let (lat, lon, _alt_m) = receiver_geodetic(q)?;
    let base = cfg.water_level_url.as_deref().unwrap_or(PEGELONLINE_BASE);
    let catalog_url = format!("{base}/stations.json");
    let (catalog, mut raw) = fetch_json_url(&catalog_url, cfg.timeout_s)?;
    let Some(rows) = catalog.as_array() else {
        return Ok(status_satz(
            q,
            "pending",
            "PEGELONLINE station catalog is not an array",
            now,
            &catalog_url,
            &format!("sha256:{}", sha256_hex(&raw)),
        ));
    };
    let mut best: Option<(f64, Value)> = None;
    for row in rows {
        let (Some(st_lat), Some(st_lon)) = (
            row.get("latitude").and_then(Value::as_f64),
            row.get("longitude").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let d = haversine_km(lat, lon, st_lat, st_lon);
        if d <= cfg.radius_km && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, row.clone()));
        }
    }
    let Some((_, station)) = best else {
        return Ok(status_satz(
            q,
            "no_coverage",
            "no PEGELONLINE station coverage for query hull",
            now,
            &catalog_url,
            &format!("sha256:{}", sha256_hex(&raw)),
        ));
    };
    let uuid = station
        .get("uuid")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let unit_url = format!("{base}/stations/{uuid}/W.json");
    let unit_doc = match fetch_json_url(&unit_url, cfg.timeout_s) {
        Ok((v, r)) => {
            raw.extend_from_slice(&r);
            Some(v)
        }
        Err(_) => None,
    };
    let current_url = format!("{base}/stations/{uuid}/W/currentmeasurement.json");
    let current = match fetch_json_url(&current_url, cfg.timeout_s) {
        Ok((v, r)) => {
            raw.extend_from_slice(&r);
            Some(v)
        }
        Err(_) => None,
    };
    let readings = vec![(station, unit_doc, current)];
    Ok(pegel_satz_from_readings(
        q,
        lat,
        lon,
        cfg.radius_km,
        &readings,
        &raw,
        now,
        &current_url,
    ))
}

fn live_solar_wind(q: &Query, cfg: &Config, now: &str) -> Result<Value, QueryError> {
    let wind_url = cfg.solar_wind_url.as_deref().unwrap_or(SWPC_WIND_URL);
    let mag_url = cfg.solar_mag_url.as_deref().unwrap_or(SWPC_MAG_URL);
    let (wind, rw) = fetch_json_url(wind_url, cfg.timeout_s)?;
    let (mag, rm) = fetch_json_url(mag_url, cfg.timeout_s)?;
    let mut raw = rw;
    raw.extend_from_slice(&rm);
    Ok(solar_wind_satz_from_payloads(
        q, &wind, &mag, &raw, now, wind_url, false,
    ))
}

fn live_kp(q: &Query, cfg: &Config, now: &str) -> Result<Value, QueryError> {
    let url = cfg.kp_index_url.as_deref().unwrap_or(SWPC_KP_URL);
    let (payload, raw) = fetch_json_url(url, cfg.timeout_s)?;
    Ok(kp_satz_from_payload(q, &payload, &raw, now, url, false))
}

fn live_planetary(q: &Query, cfg: &Config, now: &str) -> Result<Value, QueryError> {
    if planetary_surface_body().as_deref() != Some(q.body.as_str()) {
        return Ok(status_satz(
            q,
            "pending",
            "planetary_surface mapping covers the declared surface body only",
            now,
            cfg.planetary_surface_url
                .as_deref()
                .unwrap_or(MOLA_MEGDR_URL),
            &format!("sha256:{}", sha256_hex(b"")),
        ));
    }
    let url = cfg
        .planetary_surface_url
        .as_deref()
        .unwrap_or(MOLA_MEGDR_URL);
    let raw = fetch_bytes_url(url, cfg.timeout_s)?;
    Ok(planetary_satz_from_megdr(q, &raw, now, url))
}

fn gravity_now_unix() -> Option<f64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs_f64())
}

fn gravity_cache_default_path() -> PathBuf {
    omegaflow::archivar::cache_root()
        .join("icgem.gfz.de")
        .join("EGM96.gfc")
}

fn gravity_cache_path(cfg: &Config) -> PathBuf {
    match &cfg.gravity_cache_path {
        Some(path) => path.clone(),
        None => gravity_cache_default_path(),
    }
}

fn gravity_meta_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".meta");
    PathBuf::from(name)
}

fn validate_gravity_model(url: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("gravity model is empty".to_string());
    }
    if url == EGM96_URL {
        let actual = sha256_hex(bytes);
        if actual != EGM96_SHA256 {
            return Err(format!("EGM96 sha256 mismatch: {actual}"));
        }
        return Ok(());
    }
    let text = String::from_utf8_lossy(bytes);
    if !text.contains("begin_of_head") || !text.contains("end_of_head") {
        return Err("gravity model has no complete ICGEM gfc head".to_string());
    }
    Ok(())
}

fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    let name = match path.file_name().and_then(|n| n.to_str()) {
        Some(name) => name,
        None => {
            return Err(format!(
                "gravity model cache path has no name: {}",
                path.display()
            ));
        }
    };
    let seq = GRAVITY_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.tmp.{}.{seq}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("rename {}: {e}", path.display()));
    }
    Ok(())
}

static GRAVITY_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn store_gravity_model_cache(
    url: &str,
    path: &Path,
    bytes: &[u8],
    fetched_at_unix: f64,
) -> Result<(), String> {
    let digest = sha256_hex(bytes);
    atomic_write_bytes(path, bytes)?;
    let meta = json!({
        "url": url,
        "sha256": digest,
        "bytes": bytes.len(),
        "fetched_at_unix": fetched_at_unix,
    })
    .to_string();
    atomic_write_bytes(&gravity_meta_path(path), meta.as_bytes())
}

fn read_gravity_model_cache(
    url: &str,
    path: &Path,
    ttl_s: u64,
    now_unix: f64,
) -> Option<(Vec<u8>, f64)> {
    let meta_text = std::fs::read_to_string(gravity_meta_path(path)).ok()?;
    let meta: Value = serde_json::from_str(&meta_text).ok()?;
    let meta_url = meta.get("url")?.as_str()?;
    if meta_url != url {
        return None;
    }
    let expected_sha = meta.get("sha256")?.as_str()?;
    let expected_bytes = meta.get("bytes")?.as_u64()?;
    let fetched_at_unix = meta.get("fetched_at_unix")?.as_f64()?;
    if ttl_s > 0 {
        let age = now_unix - fetched_at_unix;
        if !(0.0..ttl_s as f64).contains(&age) {
            return None;
        }
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 != expected_bytes {
        return None;
    }
    if sha256_hex(&bytes) != expected_sha {
        return None;
    }
    validate_gravity_model(url, &bytes).ok()?;
    Some((bytes, fetched_at_unix))
}

struct GravityMemoryEntry {
    fetched_at_unix: f64,
    bytes: Arc<Vec<u8>>,
}

fn gravity_memory_cache() -> &'static Mutex<HashMap<String, GravityMemoryEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, GravityMemoryEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn gravity_memory_key(url: &str, path: &Path) -> String {
    format!("{url}\n{}", path.display())
}

fn gravity_memory_get(key: &str, ttl_s: u64, now_unix: f64) -> Option<Vec<u8>> {
    let mut cache = gravity_memory_cache().lock().ok()?;
    let stale = match cache.get(key) {
        Some(entry) if ttl_s > 0 => {
            let age = now_unix - entry.fetched_at_unix;
            !(0.0..ttl_s as f64).contains(&age)
        }
        Some(_) => false,
        None => return None,
    };
    if stale {
        cache.remove(key);
        return None;
    }
    cache.get(key).map(|entry| (*entry.bytes).clone())
}

fn gravity_memory_put(key: String, fetched_at_unix: f64, bytes: Vec<u8>) {
    if let Ok(mut cache) = gravity_memory_cache().lock() {
        cache.insert(
            key,
            GravityMemoryEntry {
                fetched_at_unix,
                bytes: Arc::new(bytes),
            },
        );
    }
}

fn load_gravity_model_with<F>(
    url: &str,
    cache_path: &Path,
    ttl_s: u64,
    now_unix: f64,
    fetch: F,
) -> Result<Vec<u8>, QueryError>
where
    F: FnOnce(&str) -> Result<Vec<u8>, QueryError>,
{
    let key = gravity_memory_key(url, cache_path);
    if let Some(bytes) = gravity_memory_get(&key, ttl_s, now_unix) {
        return Ok(bytes);
    }
    if let Some((bytes, fetched_at_unix)) =
        read_gravity_model_cache(url, cache_path, ttl_s, now_unix)
    {
        gravity_memory_put(key, fetched_at_unix, bytes.clone());
        return Ok(bytes);
    }
    let fetched = fetch(url)?;
    validate_gravity_model(url, &fetched)
        .map_err(|message| service("upstream_invalid", message))?;
    if let Err(reason) = store_gravity_model_cache(url, cache_path, &fetched, now_unix) {
        eprintln!(
            "gravity model cache {} stays unwritten: {reason}",
            cache_path.display()
        );
    }
    gravity_memory_put(key, now_unix, fetched.clone());
    Ok(fetched)
}

fn load_gravity_model(
    url: &str,
    cache_path: &Path,
    ttl_s: u64,
    timeout_s: u64,
) -> Result<Vec<u8>, QueryError> {
    let now_unix =
        gravity_now_unix().ok_or_else(|| service("clock_absent", "system clock returned void"))?;
    load_gravity_model_with(url, cache_path, ttl_s, now_unix, |url| {
        fetch_bytes_url(url, timeout_s)
    })
}

fn spawn_gravity_prewarm(cfg: &Config) {
    let url = match &cfg.gravity_model_url {
        Some(url) => url.clone(),
        None => EGM96_URL.to_string(),
    };
    let path = gravity_cache_path(cfg);
    let ttl_s = cfg.gravity_cache_ttl_s;
    let timeout_s = cfg.gravity_fetch_timeout_s.max(GRAVITY_PREWARM_TIMEOUT_S);
    std::thread::spawn(
        move || match load_gravity_model(&url, &path, ttl_s, timeout_s) {
            Ok(bytes) => eprintln!(
                "gravity model ready: {} bytes at {}",
                bytes.len(),
                path.display()
            ),
            Err(reason) => eprintln!(
                "gravity model prewarm pending: {} ({})",
                reason.message,
                path.display()
            ),
        },
    );
}

fn live_gravity_geoid(q: &Query, cfg: &Config, now: &str) -> Result<Value, QueryError> {
    let url = cfg.gravity_model_url.as_deref().unwrap_or(EGM96_URL);
    let raw = load_gravity_model(
        url,
        &gravity_cache_path(cfg),
        cfg.gravity_cache_ttl_s,
        cfg.gravity_fetch_timeout_s,
    )?;
    gravity_geoid_satz_from_egm96(q, &q.select[0], &raw, now, url)
}

const FIXTURE_HAPI_PAYLOAD: &str = r#"{"HAPI":"3.1","status":{"code":1200,"message":"ok"},"data":[["2026-12-23T00:00Z",[11064.8000,2745.7000,52207.4000],99999.0000]]}"#;
const FIXTURE_PEGEL_STATION_MEASURED: &str = r#"{"uuid":"7398029b-c6a1-484f-b1f6-1afe568ee1e2","number":"5970026","shortname":"GRAUERORT REEDE","longname":"GRAUERORT REEDE","agency":"STANDORT HAMBURG","longitude":9.494796,"latitude":53.679150,"water":{"shortname":"ELBE","longname":"ELBE"}}"#;
const FIXTURE_PEGEL_STATION_GAP: &str = r#"{"uuid":"28ec91e8-90c0-44d1-8fd2-b0b64c00c43b","number":"5970010","shortname":"ABBENFLETH SPERRWERK","longname":"ABBENFLETH SPERRWERK","longitude":9.494307,"latitude":53.668963}"#;
const FIXTURE_PEGEL_UNIT_MEASURED: &str = concat!(
    r#"{"shortname":"W","longname":"WASSERSTAND ROHDATEN","unit":"cm","equidistance":1,"gaugeZero":{"unit":"m. "#,
    "\u{fc}",
    r#". NHN","value":-5.035,"validFrom":"2019-11-01"}}"#
);
const FIXTURE_PEGEL_CURRENT_MEASURED: &str = r#"{"timestamp":"2026-12-24T18:27:00+01:00","value":598.0,"stateMnwMhw":"unknown","stateNswHsw":"unknown"}"#;
const FIXTURE_SWPC_WIND: &str = r#"[{"time_tag":"2026-12-24T17:13:00","active":true,"source":"SOLAR1","proton_speed":553.9,"proton_temperature":504720.0,"proton_density":6.19,"overall_quality":0},{"time_tag":"2026-12-24T00:40:00","active":true,"source":"SOLAR1","proton_speed":null,"proton_temperature":null,"proton_density":null,"overall_quality":0}]"#;
const FIXTURE_SWPC_MAG: &str = r#"[{"time_tag":"2026-12-24T17:13:00","active":true,"source":"SOLAR1","bt":8.59,"bx_gse":-7.19,"by_gse":2.77,"bz_gse":-2.40,"bx_gsm":-7.19,"by_gsm":2.84,"bz_gsm":-2.29,"sample_size":60,"overall_quality":0}]"#;
const FIXTURE_SWPC_KP: &str = r#"[{"time_tag":"2026-12-24T09:00:00","Kp":4.0,"a_running":27,"station_count":8},{"time_tag":"2026-12-24T12:00:00","Kp":4.67,"a_running":39,"station_count":8}]"#;

fn planetary_surface_body() -> Option<String> {
    include_str!("../../../../src/archivar/kernels/naif_body_ids.tsv")
        .lines()
        .skip(1)
        .find_map(|line| {
            let mut parts = line.split('\t');
            let id: i32 = parts.next()?.parse().ok()?;
            let name = parts.next()?;
            (id == PLANETARY_SURFACE_NAIF_ID).then(|| name.to_string())
        })
}

fn planetary_surface_body_or_absent() -> String {
    match planetary_surface_body() {
        Some(value) => value,
        None => "absent".to_string(),
    }
}

fn fixture_receiver_body() -> String {
    match receiver_body() {
        Some(value) => value,
        None => panic!("receiver_models.tsv carries no body"),
    }
}

fn field_fixture_satz(field: &str) -> Value {
    let now = "2026-12-24T17:30:00Z";
    match field {
        "ground_magnetic_field" => {
            let q = fixture_field_query(
                field,
                851256069.183674,
                &fixture_receiver_body(),
                [3783245.055, 901645.0, 5038219.1],
            );
            let payload: Value =
                serde_json::from_str(FIXTURE_HAPI_PAYLOAD).expect("fixture HAPI payload");
            magnetic_satz_from_hapi(
                &q,
                &payload,
                FIXTURE_HAPI_PAYLOAD.as_bytes(),
                now,
                "https://imag-data.bgs.ac.uk/GIN_V1/hapi/data?id=sod/best-avail/PT1M/xyzf&start=2026-12-23T00:00:00Z&stop=2026-12-23T00:01:00Z&format=json",
            )
        }
        "water_level" => {
            let q = fixture_field_query(
                field,
                851405289.183722,
                &fixture_receiver_body(),
                [3734157.624, 624213.715, 5115728.537],
            );
            let station_m: Value =
                serde_json::from_str(FIXTURE_PEGEL_STATION_MEASURED).expect("fixture station");
            let station_g: Value =
                serde_json::from_str(FIXTURE_PEGEL_STATION_GAP).expect("fixture station");
            let unit_m: Value =
                serde_json::from_str(FIXTURE_PEGEL_UNIT_MEASURED).expect("fixture unit");
            let current_m: Value =
                serde_json::from_str(FIXTURE_PEGEL_CURRENT_MEASURED).expect("fixture current");
            let readings = vec![
                (station_m, Some(unit_m), Some(current_m)),
                (station_g, None, None),
            ];
            let mut raw = Vec::new();
            raw.extend_from_slice(FIXTURE_PEGEL_STATION_MEASURED.as_bytes());
            raw.extend_from_slice(FIXTURE_PEGEL_STATION_GAP.as_bytes());
            raw.extend_from_slice(FIXTURE_PEGEL_UNIT_MEASURED.as_bytes());
            raw.extend_from_slice(FIXTURE_PEGEL_CURRENT_MEASURED.as_bytes());
            pegel_satz_from_readings(
                &q,
                53.68,
                9.49,
                250.0,
                &readings,
                &raw,
                now,
                "https://pegelonline.wsv.de/webservices/rest-api/v2/stations/7398029b-c6a1-484f-b1f6-1afe568ee1e2/W/currentmeasurement.json",
            )
        }
        "solar_wind" | "solar_wind_kp" => {
            let mut q = fixture_field_query(
                field,
                851404449.183722,
                &fixture_receiver_body(),
                [3783245.055, 901645.0, 5038219.1],
            );
            if field == "solar_wind" {
                q.select = vec!["solar_wind".to_string(), "kp_index".to_string()];
            }
            let mut q_wind = q.clone();
            q_wind.select = vec!["solar_wind".to_string()];
            let mut q_kp = q.clone();
            q_kp.select = vec!["kp_index".to_string()];
            let wind: Value = serde_json::from_str(FIXTURE_SWPC_WIND).expect("fixture wind");
            let mag: Value = serde_json::from_str(FIXTURE_SWPC_MAG).expect("fixture mag");
            let kp: Value = serde_json::from_str(FIXTURE_SWPC_KP).expect("fixture kp");
            let mut raw = Vec::new();
            raw.extend_from_slice(FIXTURE_SWPC_WIND.as_bytes());
            raw.extend_from_slice(FIXTURE_SWPC_MAG.as_bytes());
            let wind_satz = solar_wind_satz_from_payloads(
                &q_wind,
                &wind,
                &mag,
                &raw,
                now,
                "https://services.swpc.noaa.gov/json/rtsw/rtsw_wind_1m.json",
                true,
            );
            let kp_raw = FIXTURE_SWPC_KP.as_bytes();
            let kp_satz = kp_satz_from_payload(&q_kp, &kp, kp_raw, now, SWPC_KP_URL, false);
            merge_field_parts(&q, &[wind_satz, kp_satz], now)
        }
        "kp_index" => {
            let q = fixture_field_query(
                field,
                851385669.183716,
                &fixture_receiver_body(),
                [3783245.055, 901645.0, 5038219.1],
            );
            let payload: Value = serde_json::from_str(FIXTURE_SWPC_KP).expect("fixture kp");
            kp_satz_from_payload(
                &q,
                &payload,
                FIXTURE_SWPC_KP.as_bytes(),
                now,
                SWPC_KP_URL,
                true,
            )
        }
        "planetary_surface" => {
            let q = fixture_field_query(
                field,
                851405289.183722,
                &planetary_surface_body_or_absent(),
                [3396000.0, 0.0, 0.0],
            );
            let source = field_source(
                "nasa_pds",
                "NASA PDS Geosciences / MGS MOLA MEGDR",
                "NASA PDS MGS MOLA MEGDR · PD-USGov",
            );
            let station = json!({
                "id": "pds:mgs:mola:megt90n000cb",
                "name": "Mars MOLA MEGDR topography (4 ppd)",
                "lat_deg": 0.0,
                "lon_deg": 0.0,
                "distance_km": null,
                "source": source,
                "license": source["license"],
                "observed_at_utc": now,
                "body": planetary_surface_body_or_absent(),
                "productId": "MGS-M-MOLA-5-MEGDR-L3-V1.0/MEGT90N000CB.IMG",
                "coordinateSystem": "IAU2000 planetocentric body-fixed",
                "dataSetId": "MGS-M-MOLA-5-MEGDR-L3-V1.0",
                "gridCell": {"line": 361, "sample": 1, "lines": 720, "samples": 1440},
                "coverage": {"start": "1997-09-15T19:10:00.000", "stop": "2001-06-30T11:10:40.000"},
            });
            let series = vec![live_series(
                (
                    "planetary_surface",
                    "Mars surface topography (MOLA MEGDR)",
                    "m",
                    &q.t_string(),
                    now,
                    Some(-1495.0),
                    Some("-1495".to_string()),
                    "published_grid",
                    "copied",
                    Vec::new(),
                ),
                (
                    &station,
                    &source,
                    Some(json!({
                        "body": planetary_surface_body_or_absent(),
                        "productId": "MGS-M-MOLA-5-MEGDR-L3-V1.0/MEGT90N000CB.IMG",
                        "referenceSurface": "Mars areoid (IAU2000)",
                        "coordinateSystem": "IAU2000 planetocentric body-fixed",
                    })),
                ),
            )];
            let rows = vec![field_row(
                0,
                "planetary_surface",
                "pds:mgs:mola:megt90n000cb",
                true,
                None,
            )];
            let mut sources = BTreeMap::new();
            sources.insert("nasa_pds".to_string(), source);
            let raw = format!(
                "{}\n{}",
                "MGS-M-MOLA-5-MEGDR-L3-V1.0/MEGT90N000CB.IMG",
                "https://pds-geosciences.wustl.edu/mgs/mgs-m-mola-5-megdr-l3-v1/mgsl_300x/meg004/megt90n000cb.img"
            );
            assemble_field_satz(
                (
                    &q,
                    "planetary_surface",
                    "ICRS/TDB query planetary_surface fixture",
                    now,
                ),
                (series, rows),
                (
                    &sources,
                    raw.as_bytes(),
                    "https://pds-geosciences.wustl.edu/mgs/mgs-m-mola-5-megdr-l3-v1/mgsl_300x/meg004/megt90n000cb.img",
                    json!({
                        "productId": "MGS-M-MOLA-5-MEGDR-L3-V1.0/MEGT90N000CB.IMG",
                        "checksum": format!("sha256:{MOLA_MEGDR_SHA256}")
                    }),
                ),
            )
        }
        "gravity_field" | "geoid" => {
            let q = fixture_field_query(
                field,
                851405289.183722,
                &fixture_receiver_body(),
                [3783245.055, 901645.0, 5038219.1],
            );
            let source = field_source(
                "gfz_icgem",
                "GFZ ICGEM EGM96",
                "GFZ ICGEM EGM96 · CC-BY-4.0",
            );
            let model_meta = json!({
                "name": "EGM96",
                "degree": 360,
                "url": EGM96_URL,
                "license": source["license"],
                "syntax": "ICGEM gfc",
            });
            let (value, label, unit, key) = if field == "geoid" {
                (39.561_f64, "Geoid height (EGM96)", "m", "geoid")
            } else {
                (
                    9.813_003_837_917_835_f64,
                    "Gravity acceleration (EGM96)",
                    "m/s2",
                    "gravity_field",
                )
            };
            let station = json!({
                "id": format!("icgem:EGM96:{:.5}:{:.5}", 52.52, 13.405),
                "name": format!("EGM96 {} at Berlin fixture point", if field == "geoid" {"geoid height"} else {"gravity acceleration"}),
                "lat_deg": 52.52,
                "lon_deg": 13.405,
                "distance_km": 0.0,
                "source": source,
                "license": source["license"],
                "observed_at_utc": now,
                "referenceModel": "EGM96",
                "model": model_meta.clone(),
            });
            let series = vec![live_series(
                (
                    key,
                    label,
                    unit,
                    &q.t_string(),
                    now,
                    Some(value),
                    Some(format!("{value}")),
                    "model_evaluated",
                    "evaluated",
                    Vec::new(),
                ),
                (
                    &station,
                    &source,
                    Some(json!({"referenceModel": "EGM96", "model": model_meta.clone()})),
                ),
            )];
            let rows = vec![field_row(
                0,
                key,
                &format!("icgem:EGM96:{:.5}:{:.5}", 52.52, 13.405),
                true,
                None,
            )];
            let mut sources = BTreeMap::new();
            sources.insert("gfz_icgem".to_string(), source);
            let raw = format!("{}\nEGM96 degree 360", EGM96_URL);
            assemble_field_satz(
                (&q, field, &format!("ICRS/TDB query {field} fixture"), now),
                (series, rows),
                (
                    &sources,
                    raw.as_bytes(),
                    EGM96_URL,
                    json!({
                        "model": model_meta,
                        "checksum": format!("sha256:{EGM96_SHA256}")
                    }),
                ),
            )
        }
        _ => status_satz(
            &fixture_query_as_query(),
            "pending",
            "unknown field fixture",
            now,
            "https://omegaflow.space/register/query",
            &format!("sha256:{}", sha256_hex(field.as_bytes())),
        ),
    }
}

fn fixture_query_as_query() -> Query {
    parse_query_text(&fixture_query_text()).expect("built-in fixture query is valid")
}

fn receiver_body() -> Option<String> {
    include_str!("../../../../src/archivar/kernels/receiver_models.tsv")
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .and_then(|line| line.split_whitespace().next())
        .map(str::to_string)
}

fn fixture_query_text() -> String {
    let body = match receiver_body() {
        Some(body) => body,
        None => String::new(),
    };
    FIXTURE_QUERY_JSON.replace("__BODY__", &body)
}

fn fixture_query() -> Value {
    serde_json::from_str(&fixture_query_text()).expect("built-in fixture query is valid JSON")
}

fn fixture_provenance(status: &str, _body: &Value) -> Value {
    let checksum = format!(
        "sha256:{}",
        sha256_hex(format!("omegaflow-fixture:{status}").as_bytes())
    );
    json!({
        "accessURL": format!("https://omegaflow.space/register/query/fixtures/{status}.json"),
        "checksum": checksum,
        "publisher": "Omegaflow fixture",
        "mediaType": "application/json",
        "retrievedAt": "2026-12-23",
        "wasGeneratedBy": "omegaflow-register-icrs-query 1.0 (fixture)",
    })
}

fn fixture_series(key: &str, name: &str, unit: &str, value: Option<f64>, status: &str) -> Value {
    json!({
        "observedProperty": {"key": key, "name": name},
        "procedure": "omegaflow-register-icrs-query 1.0 (fixture)",
        "unit": unit,
        "phenomenonTime": {"start": FIXTURE_T_STR, "end": FIXTURE_T_STR},
        "temporalResolution": null,
        "samples": [{"t": FIXTURE_T_STR, "value": value, "raw": value.map(|v| v.to_string()), "quality": if value.is_some() {"ok"} else {"missing"}}],
        "resultStatus": if value.is_some() { "measured" } else { "pending" },
        "method": if status == "interpolated" || status == "predicted" { "evaluated" } else { "copied" },
        "transforms": [],
        "station": {
            "id": "fixture:001",
            "name": "Fixture station",
            "lat_deg": 52.52,
            "lon_deg": 13.405,
            "distance_km": 0.0,
        },
        "source": {"id": "open-meteo", "label": "Fixture source", "attribution": "Fixture data, CC-BY-4.0", "license": {"id": "CC-BY-4.0", "url": "https://creativecommons.org/licenses/by/4.0/"}},
    })
}

fn fixture_satz(status: &str) -> Value {
    let qval = fixture_query();
    let body = match receiver_body() {
        Some(body) => body,
        None => String::new(),
    };
    let mut series = Vec::new();
    let mut rows = Vec::new();
    let mut truncated_reason = None;
    let mut result_status = status;
    match status {
        "measured" => {
            series.push(fixture_series(
                "air_temperature",
                "air_temperature",
                "°C",
                Some(12.5),
                status,
            ));
            series.push(fixture_series(
                "pressure",
                "pressure",
                "hPa",
                Some(1013.2),
                status,
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "air_temperature", "stationId": "fixture:001", "resultStatus": "measured"}));
            rows.push(json!({"seriesIndex": 1, "observedProperty": "pressure", "stationId": "fixture:001", "resultStatus": "measured"}));
        }
        "interpolated" | "predicted" => {
            let value = if status == "interpolated" { 12.4 } else { 12.8 };
            series.push(fixture_series(
                "air_temperature",
                "air_temperature",
                "°C",
                Some(value),
                status,
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "air_temperature", "stationId": "fixture:001", "resultStatus": status}));
        }
        "pending" => {
            series.push(fixture_series(
                "air_temperature",
                "air_temperature",
                "°C",
                None,
                status,
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "air_temperature", "stationId": "fixture:001", "resultStatus": "pending", "reason": "not reported"}));
        }
        "pending_model" => {
            series.push(fixture_series(
                "air_temperature",
                "air_temperature",
                "°C",
                None,
                status,
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "air_temperature", "stationId": "fixture:001", "resultStatus": "pending_model", "reason": "channel/medium descriptor absent"}));
        }
        "absent" => {
            series.push(fixture_series(
                "station_weather",
                "station_weather",
                "1",
                None,
                status,
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "station_weather", "stationId": "fixture:001", "resultStatus": "absent", "reason": "no record in declared coverage"}));
        }
        "no_coverage" => {
            series.push(fixture_series(
                "station_weather",
                "station_weather",
                "1",
                None,
                status,
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "station_weather", "stationId": "fixture:001", "resultStatus": "no_coverage", "reason": "no station coverage for query hull"}));
        }
        "truncated" => {
            series.push(fixture_series(
                "air_temperature",
                "air_temperature",
                "°C",
                Some(12.5),
                status,
            ));
            series.push(fixture_series(
                "pressure",
                "pressure",
                "hPa",
                Some(1013.2),
                status,
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "air_temperature", "stationId": "fixture:001", "resultStatus": "measured"}));
            rows.push(json!({"seriesIndex": 1, "observedProperty": "pressure", "stationId": "fixture:001", "resultStatus": "measured"}));
            truncated_reason = Some("max_series");
        }
        "mixed" => {
            series.push(fixture_series(
                "air_temperature",
                "air_temperature",
                "°C",
                Some(12.5),
                status,
            ));
            series.push(fixture_series("pressure", "pressure", "hPa", None, status));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "air_temperature", "stationId": "fixture:001", "resultStatus": "measured"}));
            rows.push(json!({"seriesIndex": 1, "observedProperty": "pressure", "stationId": "fixture:001", "resultStatus": "pending", "reason": "not reported"}));
            result_status = "mixed";
        }
        _ => {
            series.push(fixture_series(
                "station_weather",
                "station_weather",
                "1",
                None,
                "pending",
            ));
            rows.push(json!({"seriesIndex": 0, "observedProperty": "station_weather", "stationId": "fixture:001", "resultStatus": "pending"}));
            result_status = "pending";
        }
    }
    let measured = rows
        .iter()
        .filter(|r| r.get("resultStatus").and_then(Value::as_str) == Some("measured"))
        .count();
    let pending = rows.len().saturating_sub(measured);
    let counts = json!({"measured": measured, "pending": pending, "total": rows.len()});
    json!({
        "id": format!("fixture:icrs-query:{status}"),
        "title": format!("Omegaflow ICRS/TDB query fixture — {status}"),
        "version": "1",
        "citation": "Omegaflow ICRS/TDB query contract fixture",
        "featureOfInterest": {"type": "station_network", "name": "station_weather"},
        "frame": "ICRS",
        "center": body,
        "timeScale": "TDB",
        "resultTime": "2026-12-23",
        "series": series,
        "provenance": fixture_provenance(status, &qval),
        "license": {"id": "CC-BY-4.0", "url": "https://creativecommons.org/licenses/by/4.0/"},
        "schema": SCHEMA,
        "query": qval,
        "queryHash": format!("sha256:{}", sha256_hex(fixture_query_text().as_bytes())),
        "resultStatus": result_status,
        "rows": rows,
        "counts": counts,
        "answerMeta": {
            "enclosure_version": ENCLOSURE_VERSION,
            "model_version": MODEL_VERSION,
            "catalog_version": CATALOG_VERSION,
            "ephemeris_version": EPHEMERIS_VERSION,
            "eop_version": EOP_VERSION,
            "lsk_version": LSK_VERSION,
            "rho_m": C_LIGHT * 1.0,
            "front_m": C_LIGHT * 1.0,
            "pad_terms": [
                {"name": "delta_t_uncertainty_s", "value": 1.0},
                {"name": "delta_t_latency_s", "value": 0.0},
            ],
            "truncated_reason": truncated_reason,
        },
    })
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))
}

fn write_fixtures(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let mut manifest = Vec::new();
    let mut rendered: Vec<(String, String)> = Vec::new();
    for status in FIXTURE_STATUSES {
        let satz = fixture_satz(status);
        let text = serde_json::to_string_pretty(&satz).map_err(|e| e.to_string())? + "\n";
        let file = format!("{status}.json");
        manifest.push(json!({
            "status": status,
            "file": file,
            "sha256": format!("sha256:{}", sha256_hex(text.as_bytes())),
            "bytes": text.len(),
        }));
        rendered.push((file, text));
    }
    for field in FIELD_FIXTURES {
        let satz = field_fixture_satz(field);
        let text = serde_json::to_string_pretty(&satz).map_err(|e| e.to_string())? + "\n";
        let file = format!("{field}.json");
        manifest.push(json!({
            "field": field,
            "file": file,
            "sha256": format!("sha256:{}", sha256_hex(text.as_bytes())),
            "bytes": text.len(),
        }));
        rendered.push((file, text));
    }
    let index = json!({
        "schema": "omegaflow.icrs_query.fixtures/v1",
        "generatedAt": "2026-12-24",
        "fixtures": manifest,
    });
    rendered.push((
        "manifest.json".to_string(),
        serde_json::to_string_pretty(&index).map_err(|e| e.to_string())? + "\n",
    ));
    for (file, text) in rendered {
        write_atomic(&dir.join(&file), &text)?;
    }
    Ok(())
}

#[derive(Clone)]
struct Config {
    station_weather_url: Option<String>,
    magnetic_url: Option<String>,
    water_level_url: Option<String>,
    solar_wind_url: Option<String>,
    solar_mag_url: Option<String>,
    kp_index_url: Option<String>,
    planetary_surface_url: Option<String>,
    gravity_model_url: Option<String>,
    gravity_cache_path: Option<PathBuf>,
    gravity_cache_ttl_s: u64,
    gravity_fetch_timeout_s: u64,
    radius_km: f64,
    timeout_s: u64,
}

fn handle_single_parsed(q: &Query, cfg: &Config, now: &str) -> Result<Value, QueryError> {
    let field = q.select[0].as_str();
    if field == "station_weather" {
        let (lat, lon, alt_m) = receiver_geodetic(q)?;
        let base = cfg.station_weather_url.as_deref().ok_or_else(|| {
            service(
                "upstream_not_configured",
                "station-weather sidecar URL is not configured",
            )
        })?;
        let (payload, raw) = fetch_station_weather(base, lat, lon, cfg.radius_km, cfg.timeout_s)?;
        return Ok(build_live_satz(
            q, &payload, &raw, lat, lon, alt_m, now, base,
        ));
    }
    match field {
        "ground_magnetic_field" => live_magnetic(q, cfg, now),
        "water_level" => live_water_level(q, cfg, now),
        "solar_wind" => live_solar_wind(q, cfg, now),
        "kp_index" => live_kp(q, cfg, now),
        "solar_wind_kp" => {
            let mut wind_q = q.clone();
            wind_q.select = vec!["solar_wind".to_string()];
            let mut kp_q = q.clone();
            kp_q.select = vec!["kp_index".to_string()];
            let wind = live_solar_wind(&wind_q, cfg, now)?;
            let kp = live_kp(&kp_q, cfg, now)?;
            Ok(merge_field_parts(q, &[wind, kp], now))
        }
        "planetary_surface" => live_planetary(q, cfg, now),
        "gravity_field" | "geoid" => live_gravity_geoid(q, cfg, now),
        _ => Err(bad("invalid_select", "unsupported select field")),
    }
}

fn merge_field_parts(q: &Query, parts: &[Value], now: &str) -> Value {
    let mut series = Vec::new();
    let mut rows = Vec::new();
    let mut sources: BTreeMap<String, Value> = BTreeMap::new();
    let mut components = Vec::new();
    let mut checksum_input = String::new();
    let mut any_truncated = false;
    for part in parts {
        let offset = series.len();
        if let Some(sa) = part.get("series").and_then(Value::as_array) {
            series.extend(sa.iter().cloned());
        }
        if let Some(ra) = part.get("rows").and_then(Value::as_array) {
            for row in ra {
                let mut row = row.clone();
                if let (Some(idx), Some(obj)) = (
                    row.get("seriesIndex").and_then(Value::as_u64),
                    row.as_object_mut(),
                ) {
                    obj.insert("seriesIndex".to_string(), json!(offset + idx as usize));
                }
                rows.push(row);
            }
        }
        if let Some(ss) = part
            .get("provenance")
            .and_then(|p| p.get("sources"))
            .and_then(Value::as_array)
        {
            for s in ss {
                if let Some(id) = s.get("id").and_then(Value::as_str) {
                    sources.entry(id.to_string()).or_insert_with(|| s.clone());
                }
            }
        }
        if let Some(p) = part.get("provenance") {
            if let Some(c) = p.get("checksum").and_then(Value::as_str) {
                checksum_input.push_str(c);
                checksum_input.push('\n');
            }
            components.push(p.clone());
        }
        if part.get("resultStatus").and_then(Value::as_str) == Some("truncated") {
            any_truncated = true;
        }
    }
    let _ = any_truncated;
    assemble_field_satz(
        (
            q,
            "multi",
            &format!("ICRS/TDB query {} at {now}", q.select.join(",")),
            now,
        ),
        (series, rows),
        (
            &sources,
            checksum_input.as_bytes(),
            "multi-source",
            json!({"components": components}),
        ),
    )
}

fn handle_query(body: &str, cfg: &Config) -> Result<Value, QueryError> {
    let q = parse_query_text(body)?;
    if q.mode == "forecast" {
        let now = iso_now().ok_or_else(|| service("clock_absent", "system clock returned void"))?;
        let base = cfg
            .station_weather_url
            .as_deref()
            .unwrap_or("https://omegaflow.space/register/query");
        return Ok(status_satz(
            &q,
            "no_coverage",
            &format!(
                "{} mapping provides observations, not forecasts",
                q.select.join(",")
            ),
            &now,
            base,
            &format!("sha256:{}", sha256_hex(b"")),
        ));
    }
    let now = iso_now().ok_or_else(|| service("clock_absent", "system clock returned void"))?;
    if q.select.len() == 1 {
        return handle_single_parsed(&q, cfg, &now);
    }
    let mut parts = Vec::new();
    for field in &q.select {
        let mut sub = q.clone();
        sub.select = vec![field.clone()];
        parts.push(handle_single_parsed(&sub, cfg, &now)?);
    }
    Ok(merge_field_parts(&q, &parts, &now))
}

fn status_phrase(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        422 => "Unprocessable Entity",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

fn write_response(stream: &mut std::net::TcpStream, code: u16, body: &str, head_only: bool) {
    let _ = write!(
        stream,
        "HTTP/1.1 {code} {}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: content-type\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status_phrase(code),
        body.len(),
        if head_only { "" } else { body }
    );
}

fn read_request(stream: &mut std::net::TcpStream) -> Option<(String, String, String)> {
    let clone = stream.try_clone().ok()?;
    let mut reader = BufReader::new(clone);
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut content_length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? == 0 {
            break;
        }
        let h = header.trim();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().ok()?;
            }
        }
    }
    if content_length > 2 * 1024 * 1024 {
        return Some((method, target, "__TOO_LARGE__".to_string()));
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some((method, target, String::from_utf8_lossy(&body).into_owned()))
}

fn serve_connection(mut stream: std::net::TcpStream, cfg: Arc<Config>) {
    let Some((method, target, body)) = read_request(&mut stream) else {
        return;
    };
    if body == "__TOO_LARGE__" {
        write_response(
            &mut stream,
            413,
            "{\"error\":{\"code\":\"payload_too_large\",\"message\":\"request body exceeds 2 MiB\"}}",
            false,
        );
        return;
    }
    let (path, _query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    if method == "OPTIONS" {
        write_response(&mut stream, 204, "", false);
        return;
    }
    if method == "GET" || method == "HEAD" {
        let head_only = method == "HEAD";
        if path == "/health" {
            let body = json!({"status": "ok", "service": "omegaflow-register-icrs-query", "schema": SCHEMA}).to_string();
            write_response(&mut stream, 200, &body, head_only);
            return;
        }
        if path == "/api/register/fixtures" || path == "/register/fixtures" {
            let body = json!({
                "schema": "omegaflow.icrs_query.fixtures/v1",
                "statuses": FIXTURE_STATUSES,
                "fields": FIELD_FIXTURES,
            })
            .to_string();
            write_response(&mut stream, 200, &body, head_only);
            return;
        }
        if let Some(name) = path
            .strip_prefix("/api/register/fixtures/")
            .or_else(|| path.strip_prefix("/register/fixtures/"))
        {
            let name = name.strip_suffix(".json").unwrap_or(name);
            if FIXTURE_STATUSES.contains(&name) {
                let body = fixture_satz(name).to_string();
                write_response(&mut stream, 200, &body, head_only);
                return;
            }
            if FIELD_FIXTURES.contains(&name) {
                let body = field_fixture_satz(name).to_string();
                write_response(&mut stream, 200, &body, head_only);
                return;
            }
            write_response(
                &mut stream,
                404,
                "{\"error\":{\"code\":\"not_found\",\"message\":\"unknown fixture\"}}",
                head_only,
            );
            return;
        }
        write_response(
            &mut stream,
            404,
            "{\"error\":{\"code\":\"not_found\",\"message\":\"unknown route\"}}",
            head_only,
        );
        return;
    }
    if method != "POST" {
        write_response(
            &mut stream,
            405,
            "{\"error\":{\"code\":\"method_not_allowed\",\"message\":\"use POST /api/register/query\"}}",
            false,
        );
        return;
    }
    if path != "/api/register/query" && path != "/register/query" {
        write_response(
            &mut stream,
            404,
            "{\"error\":{\"code\":\"not_found\",\"message\":\"unknown route\"}}",
            false,
        );
        return;
    }
    match handle_query(&body, &cfg) {
        Ok(answer) => write_response(&mut stream, 200, &answer.to_string(), false),
        Err(err) => {
            let body = json!({
                "schema": SCHEMA,
                "resultStatus": "invalid",
                "error": {"code": err.code, "message": err.message},
            })
            .to_string();
            write_response(&mut stream, err.status, &body, false);
        }
    }
}

fn serve(listen: &str, cfg: Config) -> Result<(), String> {
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    eprintln!("register_icrs_query: listening on {listen}");
    let cfg = Arc::new(cfg);
    spawn_gravity_prewarm(&cfg);
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let cfg = Arc::clone(&cfg);
                std::thread::spawn(move || serve_connection(stream, cfg));
            }
            Err(e) => eprintln!("accept returned void: {e}"),
        }
    }
    Ok(())
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn usage() -> &'static str {
    "usage: register_icrs_query --listen <addr> [--station-weather-url <url>] [--ground-magnetic-url <url>] [--water-level-url <url>] [--solar-wind-url <url>] [--solar-mag-url <url>] [--kp-index-url <url>] [--planetary-surface-url <url>] [--gravity-model-url <url>] [--gravity-cache <path>] [--gravity-cache-ttl-s <s>] [--gravity-fetch-timeout-s <s>] [--radius-km <km>] [--timeout-s <s>]\n       register_icrs_query --write-fixtures <dir>"
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}", usage());
        return;
    }
    if let Some(dir) = arg_value(&args, "--write-fixtures") {
        match write_fixtures(Path::new(&dir)) {
            Ok(()) => {
                println!(
                    "register_icrs_query: {} fixtures written to {dir}",
                    FIXTURE_STATUSES.len()
                );
                return;
            }
            Err(e) => {
                eprintln!("fixtures: {e}");
                std::process::exit(1);
            }
        }
    }
    let Some(addr) = arg_value(&args, "--listen") else {
        eprintln!("{}", usage());
        std::process::exit(2);
    };
    let radius_km = arg_value(&args, "--radius-km")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(DEFAULT_RADIUS_KM);
    let timeout_s = arg_value(&args, "--timeout-s")
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(15);
    let gravity_cache_path = arg_value(&args, "--gravity-cache")
        .or_else(|| {
            std::env::var("OMEGAFLOW_GRAVITY_CACHE")
                .ok()
                .filter(|v| !v.is_empty())
        })
        .map(PathBuf::from);
    let gravity_cache_ttl_s = arg_value(&args, "--gravity-cache-ttl-s")
        .and_then(|v| v.parse::<u64>().ok())
        .or_else(|| {
            std::env::var("OMEGAFLOW_GRAVITY_CACHE_TTL_S")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
        })
        .unwrap_or(GRAVITY_CACHE_TTL_DEFAULT_S);
    let gravity_fetch_timeout_s = arg_value(&args, "--gravity-fetch-timeout-s")
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0)
        .or_else(|| {
            std::env::var("OMEGAFLOW_GRAVITY_FETCH_TIMEOUT_S")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|v| *v > 0)
        })
        .unwrap_or(GRAVITY_FETCH_TIMEOUT_DEFAULT_S);
    let cfg = Config {
        station_weather_url: arg_value(&args, "--station-weather-url"),
        magnetic_url: arg_value(&args, "--ground-magnetic-url"),
        water_level_url: arg_value(&args, "--water-level-url"),
        solar_wind_url: arg_value(&args, "--solar-wind-url"),
        solar_mag_url: arg_value(&args, "--solar-mag-url"),
        kp_index_url: arg_value(&args, "--kp-index-url"),
        planetary_surface_url: arg_value(&args, "--planetary-surface-url"),
        gravity_model_url: arg_value(&args, "--gravity-model-url"),
        gravity_cache_path,
        gravity_cache_ttl_s,
        gravity_fetch_timeout_s,
        radius_km,
        timeout_s,
    };
    if let Err(e) = serve(&addr, cfg) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_query(mode: &str) -> String {
        let body = match receiver_body() {
            Some(body) => body,
            None => String::new(),
        };
        json!({
            "frame": "ICRS",
            "timeScale": "TDB",
            "t": 820_454_400.0,
            "mode": mode,
            "worldline": {
                "kind": "point",
                "frame": "ICRS",
                "body": body,
                "center": body,
                "position_m": [4_700_000.0, -3_000_000.0, 3_800_000.0],
                "velocity_m_s": [0.0, 0.0, 0.0],
            },
            "delta_t": {"latency_s": 0.0, "uncertainty_s": 1.0},
            "aperture": {"extent_m": 1000.0},
            "select": ["station_weather"],
            "limit": {"max_series": 10}
        })
        .to_string()
    }

    #[test]
    fn canonical_query_parses() {
        let q = parse_query_text(&sample_query("time_slice")).expect("query");
        assert_eq!(q.frame, "ICRS");
        assert_eq!(q.time_scale, "TDB");
        assert_eq!(q.mode, "time_slice");
        assert_eq!(q.select, vec!["station_weather"]);
        assert_eq!(q.max_series, Some(10));
    }

    #[test]
    fn lat_lon_query_is_not_the_contract() {
        let err = parse_query_text("{\"lat\":52.0,\"lon\":13.0}").expect_err("must reject");
        assert_eq!(err.code, "invalid_frame");
    }

    #[test]
    fn geodetic_round_trip_is_closed() {
        let p = geodetic_to_ecef(51.2993, 11.8538, 120.0).expect("ecef");
        let (lat, lon, alt) = ecef_to_geodetic(p).expect("geodetic");
        assert!((lat - 51.2993).abs() < 1e-9);
        assert!((lon - 11.8538).abs() < 1e-9);
        assert!((alt - 120.0).abs() < 1e-3);
    }

    #[test]
    fn every_fixture_is_a_record_with_series() {
        for status in FIXTURE_STATUSES {
            let satz = fixture_satz(status);
            for key in [
                "id",
                "version",
                "citation",
                "featureOfInterest",
                "frame",
                "center",
                "timeScale",
                "resultTime",
                "series",
                "provenance",
                "license",
            ] {
                assert!(satz.get(key).is_some(), "{status}: missing {key}");
            }
            let series = satz
                .get("series")
                .and_then(Value::as_array)
                .expect("series");
            assert!(!series.is_empty(), "{status}: empty series");
            assert_eq!(satz["resultStatus"], status);
        }
    }

    #[test]
    fn truncated_fixture_names_the_reason() {
        let satz = fixture_satz("truncated");
        assert_eq!(satz["resultStatus"], "truncated");
        assert_eq!(satz["answerMeta"]["truncated_reason"], "max_series");
    }

    #[test]
    fn new_select_fields_parse_and_mars_worldline_is_reserved_for_surface() {
        for field in FIELD_FIXTURES {
            let q = fixture_field_query(
                field,
                851_405_289.0,
                if field == "planetary_surface" {
                    "mars"
                } else {
                    "earth"
                },
                if field == "planetary_surface" {
                    [3_396_000.0, 0.0, 0.0]
                } else {
                    [3_783_245.0, 901_645.0, 5_038_219.0]
                },
            );
            assert_eq!(q.select, vec![field]);
        }
        let mars_rejected = parse_query_text(
            &json!({
                "frame": "ICRS",
                "timeScale": "TDB",
                "t": 820_454_400.0,
                "mode": "time_slice",
                "worldline": {
                    "kind": "point",
                    "frame": "ICRS",
                    "body": planetary_surface_body_or_absent(),
                    "center": "mars",
                    "position_m": [3_396_000.0, 0.0, 0.0],
                    "velocity_m_s": [0.0, 0.0, 0.0],
                },
                "delta_t": {"latency_s": 0.0, "uncertainty_s": 1.0},
                "select": ["station_weather"],
            })
            .to_string(),
        )
        .expect_err("mars is only accepted for planetary_surface");
        assert_eq!(mars_rejected.code, "unsupported_receiver_body");
    }

    #[test]
    fn every_field_fixture_is_a_measured_record_with_source_license() {
        for field in FIELD_FIXTURES {
            let satz = field_fixture_satz(field);
            assert_eq!(satz["schema"], SCHEMA, "{field}");
            assert!(
                satz["resultStatus"] == "measured" || satz["resultStatus"] == "mixed",
                "{field}"
            );
            assert_eq!(satz["query"]["select"][0], field, "{field}");
            assert!(
                satz["counts"]["measured"].as_u64().unwrap_or(0) > 0,
                "{field}: no measured row"
            );
            let series = satz["series"].as_array().expect("series");
            assert!(!series.is_empty(), "{field}: empty series");
            for item in series {
                assert!(
                    item["source"]["license"]["id"].is_string(),
                    "{field}: missing source license"
                );
                assert!(item["unit"].is_string(), "{field}: missing unit");
                assert!(
                    item["resultStatus"] == "measured" || item["resultStatus"] == "pending",
                    "{field}: series status must stay on the value/gap axis"
                );
                if item["resultStatus"] == "pending" {
                    assert!(
                        item["samples"][0]["value"].is_null(),
                        "{field}: pending must be null"
                    );
                    assert_eq!(item["samples"][0]["quality"], "missing", "{field}");
                }
            }
            let rows = satz["rows"].as_array().expect("rows");
            assert!(!rows.is_empty(), "{field}: empty rows");
        }
    }

    #[test]
    fn field_fixtures_expose_real_gaps_as_null_not_zero() {
        let mag = field_fixture_satz("ground_magnetic_field");
        let f_row = mag["series"]
            .as_array()
            .expect("series")
            .iter()
            .find(|s| s["observedProperty"]["key"] == "f")
            .expect("f series");
        assert_eq!(f_row["resultStatus"], "pending");
        assert!(f_row["samples"][0]["value"].is_null());
        assert_eq!(f_row["samples"][0]["quality"], "missing");

        let water = field_fixture_satz("water_level");
        let water_series = water["series"].as_array().expect("series");
        assert!(
            water_series
                .iter()
                .any(|s| s["resultStatus"] == "measured" && s["unit"] == "m")
        );
        assert!(
            water_series
                .iter()
                .any(|s| s["resultStatus"] == "pending" && s["samples"][0]["value"].is_null())
        );

        let wind = field_fixture_satz("solar_wind");
        let wind_series = wind["series"].as_array().expect("series");
        assert!(
            wind_series
                .iter()
                .any(|s| s["observedProperty"]["key"] == "proton_speed"
                    && s["samples"][0]["value"] != Value::Null)
        );
        assert!(
            wind_series
                .iter()
                .any(|s| s["observedProperty"]["key"] == "proton_speed"
                    && s["samples"][0]["value"].is_null()
                    && s["resultStatus"] == "pending")
        );

        let kp = field_fixture_satz("kp_index");
        assert_eq!(kp["series"][0]["observedProperty"]["key"], "kp_index");
        assert_eq!(kp["series"][0]["unit"], "1");

        let combined = field_fixture_satz("solar_wind_kp");
        assert_eq!(combined["query"]["select"][0], "solar_wind_kp");
        let combined_series = combined["series"].as_array().expect("series");
        assert!(
            combined_series
                .iter()
                .any(|s| s["observedProperty"]["key"] == "proton_speed")
        );
        assert!(
            combined_series
                .iter()
                .any(|s| s["observedProperty"]["key"] == "kp_index")
        );

        let surface = field_fixture_satz("planetary_surface");
        assert_eq!(surface["series"][0]["body"], "mars");
        assert!(surface["series"][0]["productId"].is_string());
        assert_eq!(surface["series"][0]["samples"][0]["value"], -1495.0);
        assert_eq!(surface["series"][0]["samples"][0]["raw"], "-1495");

        for field in ["gravity_field", "geoid"] {
            let satz = field_fixture_satz(field);
            assert_eq!(satz["series"][0]["referenceModel"], "EGM96");
            assert_eq!(satz["provenance"]["model"]["name"], "EGM96");
        }
    }

    #[test]
    fn pegelonline_offset_timestamp_and_meter_conversion_are_kept() {
        assert_eq!(
            parse_iso_offset_unix("2026-12-24T18:27:00+01:00"),
            parse_iso_offset_unix("2026-12-24T17:27:00Z")
        );
        let water = field_fixture_satz("water_level");
        let measured = water["series"]
            .as_array()
            .expect("series")
            .iter()
            .find(|s| s["resultStatus"] == "measured")
            .expect("measured water level");
        assert_eq!(measured["unit"], "m");
        assert!((measured["samples"][0]["value"].as_f64().unwrap() - 5.98).abs() < 1e-9);
        assert_eq!(measured["samples"][0]["raw"], "598.0");
        assert_eq!(measured["method"], "converted");
    }

    #[test]
    fn mars_position_maps_to_planetocentric_lat_lon() {
        let q = fixture_field_query("planetary_surface", 1.0, "mars", [0.0, 3_396_000.0, 0.0]);
        let (lat, lon) = mars_body_fixed_lat_lon(&q).expect("mars lat lon");
        assert!(lat.abs() < 1e-12);
        assert!((lon - 90.0).abs() < 1e-12);
    }

    const TEST_GFC: &[u8] =
        b"begin_of_head =====\nmodelname TEST\nend_of_head =====\ngfc 0 0 1.0 0.0\n";

    fn temp_gravity_cache_path(name: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "omegaflow-gravity-test-{}-{n}-{name}",
            std::process::id()
        ))
    }

    fn clear_gravity_memory(url: &str, path: &Path) {
        if let Ok(mut cache) = gravity_memory_cache().lock() {
            cache.remove(&gravity_memory_key(url, path));
        }
    }

    #[test]
    fn gravity_cache_miss_fetches_once_and_hit_skips_network() {
        let path = temp_gravity_cache_path("hit");
        let url = "https://example.test/gravity-hit.gfc";
        let mut calls = 0;
        let first = load_gravity_model_with(url, &path, 3600, 1000.0, |requested| {
            calls += 1;
            assert_eq!(requested, url);
            Ok(TEST_GFC.to_vec())
        })
        .expect("first fetch");
        assert_eq!(calls, 1);
        assert_eq!(first, TEST_GFC);
        assert!(path.is_file());
        assert!(gravity_meta_path(&path).is_file());
        clear_gravity_memory(url, &path);
        let second = load_gravity_model_with(url, &path, 3600, 1001.0, |_| {
            panic!("network accessed on cache hit")
        })
        .expect("cache hit");
        assert_eq!(second, TEST_GFC);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn gravity_broken_cache_is_refetched_and_never_served() {
        let path = temp_gravity_cache_path("broken");
        let url = "https://example.test/gravity-broken.gfc";
        let broken = TEST_GFC
            .strip_suffix(b"end_of_head =====\ngfc 0 0 1.0 0.0\n")
            .unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, broken).unwrap();
        let meta = json!({
            "url": url,
            "sha256": sha256_hex(broken),
            "bytes": broken.len(),
            "fetched_at_unix": 1000.0,
        })
        .to_string();
        std::fs::write(gravity_meta_path(&path), meta).unwrap();
        let loaded = load_gravity_model_with(url, &path, 3600, 1000.0, |_| Ok(TEST_GFC.to_vec()))
            .expect("broken cache must refetch");
        assert_eq!(loaded, TEST_GFC);
        clear_gravity_memory(url, &path);
        let disk = load_gravity_model_with(url, &path, 3600, 1000.0, |_| {
            panic!("network accessed after cache repair")
        })
        .expect("repaired disk cache");
        assert_eq!(disk, TEST_GFC);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn gravity_failed_fetch_and_invalid_payload_leave_no_value() {
        let path = temp_gravity_cache_path("error");
        let url = "https://example.test/gravity-error.gfc";
        let err = load_gravity_model_with(url, &path, 3600, 1000.0, |_| {
            Err(service(
                "upstream_unavailable",
                "upstream returned no bytes",
            ))
        })
        .expect_err("fetch failure returns no value");
        assert_eq!(err.code, "upstream_unavailable");
        assert!(!path.exists());
        let err = load_gravity_model_with(url, &path, 3600, 1000.0, |_| {
            Ok(b"not a gravity field model".to_vec())
        })
        .expect_err("invalid payload is rejected");
        assert_eq!(err.code, "upstream_invalid");
        assert!(!path.exists());
        assert!(validate_gravity_model(EGM96_URL, TEST_GFC).is_err());
        assert!(validate_gravity_model(EGM96_URL, b"").is_err());
        assert!(validate_gravity_model(url, TEST_GFC).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn gravity_stale_cache_refetches_after_ttl() {
        let path = temp_gravity_cache_path("ttl");
        let url = "https://example.test/gravity-ttl.gfc";
        load_gravity_model_with(url, &path, 60, 1000.0, |_| Ok(TEST_GFC.to_vec()))
            .expect("initial fetch");
        clear_gravity_memory(url, &path);
        let mut calls = 0;
        let fresh = load_gravity_model_with(url, &path, 60, 2000.0, |_| {
            calls += 1;
            Ok(TEST_GFC.to_vec())
        })
        .expect("stale cache refetch");
        assert_eq!(calls, 1);
        assert_eq!(fresh, TEST_GFC);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
