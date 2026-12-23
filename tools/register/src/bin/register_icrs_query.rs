use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

use omegaflow::archivar::eop;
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

fn parse_worldline(
    root: &Map<String, Value>,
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
    if center != body || receiver_model(&body).is_none() {
        return Err(unprocessable(
            "unsupported_receiver_body",
            "station_weather requires a declared receiver body with an IAU receiver model and center equal to that body",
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

    let (worldline_kind, body, center, mut pos, mut vel, points, _) = parse_worldline(obj)?;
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

    let select = match obj.get("select") {
        None | Some(Value::Null) => vec!["station_weather".to_string()],
        Some(Value::Array(items)) if !items.is_empty() => {
            let mut out = Vec::new();
            for item in items {
                let s = item
                    .as_str()
                    .ok_or_else(|| bad("invalid_select", "select items must be strings"))?;
                if s != "station_weather" {
                    return Err(bad(
                        "invalid_select",
                        "select currently supports only station_weather",
                    ));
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
    let id = if lower.contains("cc-by-4.0") {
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
        "noaa_coops" | "ndbc" => "https://gml.noaa.gov/about/disclaimer.html",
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
            Some(license) => license,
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
            result_status = "measured";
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

fn write_fixtures(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let mut manifest = Vec::new();
    for status in FIXTURE_STATUSES {
        let satz = fixture_satz(status);
        let text = serde_json::to_string_pretty(&satz).map_err(|e| e.to_string())? + "\n";
        let file = format!("{status}.json");
        std::fs::write(dir.join(&file), &text).map_err(|e| format!("write {file}: {e}"))?;
        manifest.push(json!({
            "status": status,
            "file": file,
            "sha256": format!("sha256:{}", sha256_hex(text.as_bytes())),
            "bytes": text.len(),
        }));
    }
    let index = json!({
        "schema": "omegaflow.icrs_query.fixtures/v1",
        "generatedAt": "2026-12-23",
        "fixtures": manifest,
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&index).map_err(|e| e.to_string())? + "\n",
    )
    .map_err(|e| format!("write manifest.json: {e}"))?;
    Ok(())
}

#[derive(Clone)]
struct Config {
    station_weather_url: Option<String>,
    radius_km: f64,
    timeout_s: u64,
}

fn handle_query(body: &str, cfg: &Config) -> Result<Value, QueryError> {
    let q = parse_query_text(body)?;
    if q.select.iter().any(|s| s != "station_weather") {
        return Err(bad("invalid_select", "only station_weather is implemented"));
    }
    if q.mode == "forecast" {
        let now = iso_now().ok_or_else(|| service("clock_absent", "system clock returned void"))?;
        let base = cfg
            .station_weather_url
            .as_deref()
            .unwrap_or("https://omegaflow.space/register/query");
        return Ok(status_satz(
            &q,
            "no_coverage",
            "station_weather mapping provides observations, not forecasts",
            &now,
            base,
            "sha256:0000000000000000000000000000000000000000000000000000000000000000",
        ));
    }
    let (lat, lon, alt_m) = receiver_geodetic(&q)?;
    let base = cfg.station_weather_url.as_deref().ok_or_else(|| {
        service(
            "upstream_not_configured",
            "station-weather sidecar URL is not configured",
        )
    })?;
    let (payload, raw) = fetch_station_weather(base, lat, lon, cfg.radius_km, cfg.timeout_s)?;
    let now = iso_now().ok_or_else(|| service("clock_absent", "system clock returned void"))?;
    Ok(build_live_satz(
        &q, &payload, &raw, lat, lon, alt_m, &now, base,
    ))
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
            let body =
                json!({"schema": "omegaflow.icrs_query.fixtures/v1", "statuses": FIXTURE_STATUSES})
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
    "usage: register_icrs_query --listen <addr> [--station-weather-url <url>] [--radius-km <km>] [--timeout-s <s>]\n       register_icrs_query --write-fixtures <dir>"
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
    let cfg = Config {
        station_weather_url: arg_value(&args, "--station-weather-url"),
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
            let expected_status = if status == "mixed" {
                "measured"
            } else {
                status
            };
            assert_eq!(satz["resultStatus"], expected_status);
        }
    }

    #[test]
    fn truncated_fixture_names_the_reason() {
        let satz = fixture_satz("truncated");
        assert_eq!(satz["resultStatus"], "truncated");
        assert_eq!(satz["answerMeta"]["truncated_reason"], "max_series");
    }
}
