use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::{JsonVal, fetch_raw, parse_json, scalar_of, ymd_to_days};
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

const BIN_MAGIC: u32 = 0x4C41_4943;
const BIN_VERSION: u32 = 2;
const ERA_START_S: f64 = 1_388_534_400.0;
const WINDOW_S: f64 = 259_200.0;
const M_MIN_EVENT: f64 = 6.0;
const M_MIN_REGION: f64 = 2.0;
const HARVEST_RADIUS_KM: f64 = 2000.0;
const STATION_MAX_KM: f64 = 3000.0;
const FDSN_LIMIT: usize = 20_000;
const FILL_BGS_F: f64 = 99_999.0;
const FILL_OMNI_BZ: f64 = 999.9;
const F_MAX_NT: f64 = 100_000.0;

const BGS_STATIONS_URL: &str =
    "https://imag-data.bgs.ac.uk/GIN_V1/GINServices?Request=GetCapabilities";
const BGS_HAPI_TEMPLATE: &str = "https://imag-data.bgs.ac.uk/GIN_V1/hapi/data?id={station}/best-avail/PT1M/xyzf&start={start}Z&stop={stop}Z&format=json";
const OMNI_HAPI_TEMPLATE: &str = "https://cdaweb.gsfc.nasa.gov/hapi/data?id=OMNI2_H0_MRG1HR&time.min={start}Z&time.max={stop}Z&parameters=BZ_GSM1800&format=json";
const FDSN_CATALOG_TEMPLATE: &str = "https://earthquake.usgs.gov/fdsnws/event/1/query?format=geojson&starttime={start}&endtime={stop}&minmagnitude={mag}&orderby=time&limit={limit}";
const FDSN_REGION_TEMPLATE: &str = "https://earthquake.usgs.gov/fdsnws/event/1/query?format=geojson&starttime={start}&endtime={stop}&latitude={lat}&longitude={lon}&maxradiuskm={radius}&minmagnitude={mag}&orderby=time&limit={limit}";

#[derive(Clone)]
struct Station {
    id: String,
    lat: f64,
    lon: f64,
}

#[derive(Clone)]
struct Event {
    t0: f64,
    mag: f64,
    lat: f64,
    lon: f64,
}

struct WindowData {
    t0: f64,
    mag: f64,
    lat: f64,
    lon: f64,
    station: String,
    f: Vec<(f64, f64)>,
    bz: Vec<(f64, f64)>,
    region: Vec<(f64, f64, f64, f64)>,
}

struct Harvest {
    data: WindowData,
    f_answered: bool,
    bz_answered: bool,
    region_answered: bool,
    f_requested: bool,
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn days_to_ymd(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

fn unix_to_iso(u: f64) -> String {
    let days = u.div_euclid(86_400.0) as i64;
    let rest = (u - days as f64 * 86_400.0).floor();
    let (y, m, d) = days_to_ymd(days);
    let hh = (rest / 3600.0) as u32;
    let mm = ((rest - hh as f64 * 3600.0) / 60.0) as u32;
    let ss = (rest - hh as f64 * 3600.0 - mm as f64 * 60.0) as u32;
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}")
}

fn iso_to_unix(s: &str) -> Option<f64> {
    let (date, time) = s.trim_end_matches('Z').split_once('T')?;
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: u32 = dp.next()?.parse().ok()?;
    let d: u32 = dp.next()?.parse().ok()?;
    let days = ymd_to_days(y, m, d)? as f64;
    let mut tp = time.split(':');
    let hh: f64 = tp.next()?.parse().ok()?;
    let mm: f64 = tp.next()?.parse().ok()?;
    let ss: f64 = tp.next()?.parse().ok()?;
    if tp.next().is_some() {
        return None;
    }
    Some(days * 86_400.0 + hh * 3600.0 + mm * 60.0 + ss)
}

fn date_only_to_unix(s: &str) -> Option<f64> {
    let s = s.trim();
    let (y, m, d) = if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        (
            s.get(0..4)?.parse::<i64>().ok()?,
            s.get(4..6)?.parse::<u32>().ok()?,
            s.get(6..8)?.parse::<u32>().ok()?,
        )
    } else {
        let mut dp = s.split('-');
        (
            dp.next()?.parse::<i64>().ok()?,
            dp.next()?.parse::<u32>().ok()?,
            dp.next()?.parse::<u32>().ok()?,
        )
    };
    ymd_to_days(y, m, d).map(|v| v as f64 * 86_400.0)
}

fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6371.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    2.0 * r * a.sqrt().atan2((1.0 - a).sqrt())
}

fn fetch_text(url: &str) -> Option<String> {
    fetch_raw(url, None, &[])
}

fn parse_stations_xml(body: &str) -> Vec<Station> {
    let mut out = Vec::new();
    for obs in body.split("<Observatory>").skip(1) {
        let tag = |name: &str| -> Option<String> {
            let open = format!("<{name}>");
            let start = obs.find(&open)? + open.len();
            let end = obs[start..].find(&format!("</{name}>"))? + start;
            Some(obs[start..end].trim().to_string())
        };
        let Some(code) = tag("Code") else { continue };
        let Some(lat) = tag("Latitude").and_then(|s| s.parse::<f64>().ok()) else {
            continue;
        };
        let Some(lon) = tag("Longitude").and_then(|s| s.parse::<f64>().ok()) else {
            continue;
        };
        out.push(Station { id: code, lat, lon });
    }
    out
}

fn nearest_station<'a>(lat: f64, lon: f64, stations: &'a [Station]) -> Option<&'a Station> {
    stations
        .iter()
        .filter_map(|s| {
            let d = haversine_km(lat, lon, s.lat, s.lon);
            (d <= STATION_MAX_KM).then_some((d, s))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, s)| s)
}

fn hapi_series(body: &str, param: Option<&str>, skip: fn(f64) -> bool) -> Vec<(f64, f64)> {
    let j = match parse_json(body) {
        Some(v) => v,
        None => return Vec::new(),
    };
    let JsonVal::Obj(root) = j else {
        return Vec::new();
    };
    let Some(JsonVal::Arr(data)) = root.get("data") else {
        return Vec::new();
    };
    let mut col: HashMap<String, usize> = HashMap::new();
    if let Some(JsonVal::Arr(params)) = root.get("parameters") {
        for (i, p) in params.iter().enumerate() {
            if let JsonVal::Obj(po) = p
                && let Some(JsonVal::Str(n)) = po.get("name")
            {
                col.insert(n.clone(), i);
            }
        }
    }
    let mut out = Vec::new();
    for row in data {
        let JsonVal::Arr(cells) = row else { continue };
        let Some(JsonVal::Str(ts)) = cells.first() else {
            continue;
        };
        let Some(t) = iso_to_unix(ts) else { continue };
        let idx = match param {
            Some(p) => match col.get(p) {
                Some(&i) => i,
                None => continue,
            },
            None => match cells.len().checked_sub(1) {
                Some(i) => i,
                None => continue,
            },
        };
        let Some(v) = cells.get(idx).and_then(scalar_of) else {
            continue;
        };
        if !v.is_finite() || skip(v) {
            continue;
        }
        out.push((t, v));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn catalog_events(body: &str, mag_min: f64) -> Vec<Event> {
    let j = match parse_json(body) {
        Some(v) => v,
        None => return Vec::new(),
    };
    let JsonVal::Obj(root) = j else {
        return Vec::new();
    };
    let Some(JsonVal::Arr(features)) = root.get("features") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in features {
        let JsonVal::Obj(fm) = f else { continue };
        let prop = |key: &str| -> Option<f64> {
            match fm.get("properties") {
                Some(JsonVal::Obj(pm)) => pm.get(key).and_then(scalar_of),
                _ => None,
            }
        };
        let Some(t_ms) = prop("time") else { continue };
        let Some(mag) = prop("mag") else { continue };
        let Some(JsonVal::Arr(coords)) = (match fm.get("geometry") {
            Some(JsonVal::Obj(gm)) => gm.get("coordinates"),
            _ => None,
        }) else {
            continue;
        };
        let Some(lon) = coords.first().and_then(scalar_of) else {
            continue;
        };
        let Some(lat) = coords.get(1).and_then(scalar_of) else {
            continue;
        };
        if mag < mag_min {
            continue;
        }
        out.push(Event {
            t0: t_ms / 1000.0,
            mag,
            lat,
            lon,
        });
    }
    out
}

fn region_records(
    body: &str,
    clat: f64,
    clon: f64,
    radius_km: f64,
    t0: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let j = match parse_json(body) {
        Some(v) => v,
        None => return Vec::new(),
    };
    let JsonVal::Obj(root) = j else {
        return Vec::new();
    };
    let Some(JsonVal::Arr(features)) = root.get("features") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in features {
        let JsonVal::Obj(fm) = f else { continue };
        let Some(t_ms) = (match fm.get("properties") {
            Some(JsonVal::Obj(pm)) => pm.get("time").and_then(scalar_of),
            _ => None,
        }) else {
            continue;
        };
        let Some(mag) = (match fm.get("properties") {
            Some(JsonVal::Obj(pm)) => pm.get("mag").and_then(scalar_of),
            _ => None,
        }) else {
            continue;
        };
        let Some(JsonVal::Arr(coords)) = (match fm.get("geometry") {
            Some(JsonVal::Obj(gm)) => gm.get("coordinates"),
            _ => None,
        }) else {
            continue;
        };
        let Some(lon) = coords.first().and_then(scalar_of) else {
            continue;
        };
        let Some(lat) = coords.get(1).and_then(scalar_of) else {
            continue;
        };
        let epoch = t_ms / 1000.0;
        if epoch >= t0 || haversine_km(clat, clon, lat, lon) > radius_km {
            continue;
        }
        out.push((epoch, lat, lon, mag));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn harvest_window(ev: &Event, stations: &[Station]) -> Harvest {
    let t_start = ev.t0 - WINDOW_S;
    let start_iso = unix_to_iso(t_start);
    let stop_iso = unix_to_iso(ev.t0);
    let mut f_answered = false;
    let mut f_requested = false;
    let mut station_id = String::new();
    let mut f = Vec::new();
    if let Some(station) = nearest_station(ev.lat, ev.lon, stations) {
        station_id = station.id.clone();
        let bgs_url = BGS_HAPI_TEMPLATE
            .replace("{station}", &station.id)
            .replace("{start}", &start_iso)
            .replace("{stop}", &stop_iso);
        f_requested = true;
        if let Some(body) = fetch_text(&bgs_url) {
            f_answered = true;
            f = hapi_series(&body, None, |v| {
                v == FILL_BGS_F || v <= 0.0 || v >= F_MAX_NT
            });
        }
    }
    let region_url = FDSN_REGION_TEMPLATE
        .replace("{start}", &start_iso)
        .replace("{stop}", &stop_iso)
        .replace("{lat}", &format!("{:.4}", ev.lat))
        .replace("{lon}", &format!("{:.4}", ev.lon))
        .replace("{radius}", &format!("{HARVEST_RADIUS_KM:.0}"))
        .replace("{mag}", &format!("{M_MIN_REGION:.1}"))
        .replace("{limit}", &FDSN_LIMIT.to_string());
    let mut region = Vec::new();
    let mut region_answered = false;
    if let Some(body) = fetch_text(&region_url) {
        region_answered = true;
        region = region_records(&body, ev.lat, ev.lon, HARVEST_RADIUS_KM, ev.t0);
    }
    let omni_url = OMNI_HAPI_TEMPLATE
        .replace("{start}", &start_iso)
        .replace("{stop}", &stop_iso);
    let mut bz = Vec::new();
    let mut bz_answered = false;
    if let Some(body) = fetch_text(&omni_url) {
        bz_answered = true;
        bz = hapi_series(&body, Some("BZ_GSM1800"), |v| v == FILL_OMNI_BZ);
    }
    Harvest {
        data: WindowData {
            t0: ev.t0,
            mag: ev.mag,
            lat: ev.lat,
            lon: ev.lon,
            station: station_id,
            f,
            bz,
            region,
        },
        f_answered,
        bz_answered,
        region_answered,
        f_requested,
    }
}

fn w_u8(v: &mut Vec<u8>, x: u8) {
    v.push(x);
}
fn w_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn w_f64(v: &mut Vec<u8>, x: f64) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn w_series(v: &mut Vec<u8>, pairs: &[(f64, f64)]) {
    w_u32(v, pairs.len() as u32);
    for &(t, x) in pairs {
        w_f64(v, t);
        w_f64(v, x);
    }
}

fn w_quad(v: &mut Vec<u8>, quads: &[(f64, f64, f64, f64)]) {
    w_u32(v, quads.len() as u32);
    for &(t, a, b, x) in quads {
        w_f64(v, t);
        w_f64(v, a);
        w_f64(v, b);
        w_f64(v, x);
    }
}

fn pack_bin(windows: &[WindowData]) -> Vec<u8> {
    let mut v = Vec::new();
    w_u32(&mut v, BIN_MAGIC);
    w_u32(&mut v, BIN_VERSION);
    w_u32(&mut v, windows.len() as u32);
    for w in windows {
        w_u8(&mut v, 0);
        w_f64(&mut v, w.t0);
        w_f64(&mut v, w.mag);
        w_f64(&mut v, w.lat);
        w_f64(&mut v, w.lon);
        w_series(&mut v, &w.f);
        w_series(&mut v, &w.bz);
        w_quad(&mut v, &w.region);
        w_u32(&mut v, 0);
        w_u32(&mut v, 0);
        w_u32(&mut v, 0);
    }
    w_u32(&mut v, 0);
    v
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            eprintln!(
                "--out <laic bin> absent — usage: laic_raw_compiler --out inputs/laic.bin [--era-start YYYY-MM-DD] [--era-end YYYY-MM-DD] [--mag M] [--workers N] [--manifest PATH]"
            );
            std::process::exit(2);
        }
    };
    let era_start = match arg_value(&args, "--era-start").and_then(|v| date_only_to_unix(&v)) {
        Some(t) => t,
        None => ERA_START_S,
    };
    let now_s = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(_) => ERA_START_S,
    };
    let era_end = match arg_value(&args, "--era-end").and_then(|v| date_only_to_unix(&v)) {
        Some(t) => t,
        None => {
            eprintln!("--era-end absent — the run time {now_s} (unix seconds) stands");
            now_s
        }
    };
    let mag_min = match arg_value(&args, "--mag").and_then(|v| v.parse::<f64>().ok()) {
        Some(v) => v,
        None => {
            eprintln!("--mag absent — {M_MIN_EVENT} stands");
            M_MIN_EVENT
        }
    };
    let workers = match arg_value(&args, "--workers").and_then(|v| v.parse::<usize>().ok()) {
        Some(v) if v > 0 => v,
        Some(_) => {
            eprintln!("--workers 0 carries no workers");
            std::process::exit(2);
        }
        None => {
            eprintln!("--workers absent — 4 stands");
            4
        }
    };
    let manifest_path = arg_value(&args, "--manifest");

    let stations = match fetch_text(BGS_STATIONS_URL).and_then(|body| {
        let list = parse_stations_xml(&body);
        if list.is_empty() { None } else { Some(list) }
    }) {
        Some(list) => list,
        None => {
            eprintln!("BGS GetCapabilities returned no station list — the harvest stays void");
            std::process::exit(1);
        }
    };
    let catalog_url = FDSN_CATALOG_TEMPLATE
        .replace("{start}", &unix_to_iso(era_start))
        .replace("{stop}", &unix_to_iso(era_end))
        .replace("{mag}", &format!("{mag_min:.1}"))
        .replace("{limit}", &FDSN_LIMIT.to_string());
    let catalog_body = match fetch_text(&catalog_url) {
        Some(body) => body,
        None => {
            eprintln!("USGS FDSN catalog returned void — the harvest stays void");
            std::process::exit(1);
        }
    };
    let mut events = catalog_events(&catalog_body, mag_min);
    events.sort_by(|a, b| b.t0.total_cmp(&a.t0));
    if events.is_empty() {
        eprintln!(
            "USGS FDSN catalog carries no events M >= {mag_min} in the era — nothing to compile"
        );
        std::process::exit(1);
    }
    println!(
        "=== LAIC raw compiler: {} events M >= {mag_min} in {} … {}, {} stations, {} workers, 72 h windows ===",
        events.len(),
        unix_to_iso(era_start),
        unix_to_iso(era_end),
        stations.len(),
        workers
    );

    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel::<(usize, Harvest)>();
    let worker_count = workers.min(events.len());
    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let tx = tx.clone();
            let next = &next;
            let events = &events;
            let stations = &stations;
            scope.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= events.len() {
                        break;
                    }
                    let h = harvest_window(&events[i], stations);
                    if tx.send((i, h)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let mut slots: Vec<Option<Harvest>> = (0..events.len()).map(|_| None).collect();
        for (i, h) in rx {
            slots[i] = Some(h);
        }
        let mut windows = Vec::with_capacity(events.len());
        let mut f_ok = 0usize;
        let mut bz_ok = 0usize;
        let mut region_ok = 0usize;
        let mut f_requested = 0usize;
        let mut f_void = 0usize;
        let mut bz_void = 0usize;
        let mut region_void = 0usize;
        let mut f_cells = 0usize;
        let mut bz_cells = 0usize;
        let mut region_cells = 0usize;
        for (i, slot) in slots.into_iter().enumerate() {
            let Some(h) = slot else {
                eprintln!("event {i} carries no harvested window — the output stays incomplete");
                std::process::exit(1);
            };
            if h.f_requested {
                f_requested += 1;
                if h.f_answered {
                    f_ok += 1;
                } else {
                    f_void += 1;
                }
            }
            if h.bz_answered {
                bz_ok += 1;
            } else {
                bz_void += 1;
            }
            if h.region_answered {
                region_ok += 1;
            } else {
                region_void += 1;
            }
            f_cells += h.data.f.len();
            bz_cells += h.data.bz.len();
            region_cells += h.data.region.len();
            println!(
                "{i:>4} | {} | M {:.1} | {:>7.2} {:>8.2} | {:<3} | f {} bz {} region {}",
                unix_to_iso(h.data.t0),
                h.data.mag,
                h.data.lat,
                h.data.lon,
                h.data.station,
                h.data.f.len(),
                h.data.bz.len(),
                h.data.region.len()
            );
            windows.push(h.data);
        }
        if f_requested == 0 || f_ok == 0 || bz_ok == 0 || region_ok == 0 {
            eprintln!(
                "raw source answers incomplete: f {f_ok}/{f_requested}, bz {bz_ok}/{} , region {region_ok}/{} — no bin written",
                events.len(),
                events.len()
            );
            std::process::exit(1);
        }
        let bytes = pack_bin(&windows);
        if let Some(parent) = std::path::Path::new(&out).parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::File::create(&out).and_then(|mut f| f.write_all(&bytes)) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("write {out} returned void: {err}");
                std::process::exit(1);
            }
        }
        let sha = sha256_hex(&bytes);
        println!(
            "compiled {} event windows → {out} ({} bytes, sha256 {sha}); series cells: f {f_cells}, bz {bz_cells}, region {region_cells}; void answers: f {f_void}/{f_requested}, bz {bz_void}/{}, region {region_void}/{}",
            windows.len(),
            bytes.len(),
            events.len(),
            events.len()
        );
        if let Some(path) = manifest_path {
            let manifest = format!(
                "{{\n  \"compiler\": \"laic_raw_compiler\",\n  \"bin\": \"{out}\",\n  \"bin_bytes\": {},\n  \"bin_sha256\": \"{sha}\",\n  \"era_start\": \"{}\",\n  \"era_end\": \"{}\",\n  \"mag_min\": {mag_min},\n  \"window_s\": {WINDOW_S},\n  \"radius_km\": {HARVEST_RADIUS_KM},\n  \"station_max_km\": {STATION_MAX_KM},\n  \"stations\": {},\n  \"events\": {},\n  \"windows\": {},\n  \"f_requested\": {f_requested},\n  \"f_ok\": {f_ok},\n  \"f_void\": {f_void},\n  \"f_cells\": {f_cells},\n  \"bz_ok\": {bz_ok},\n  \"bz_void\": {bz_void},\n  \"bz_cells\": {bz_cells},\n  \"region_ok\": {region_ok},\n  \"region_void\": {region_void},\n  \"region_cells\": {region_cells},\n  \"sources\": {{\n    \"stations\": \"{BGS_STATIONS_URL}\",\n    \"f\": \"{BGS_HAPI_TEMPLATE}\",\n    \"bz\": \"{OMNI_HAPI_TEMPLATE}\",\n    \"catalog\": \"{FDSN_CATALOG_TEMPLATE}\",\n    \"region\": \"{FDSN_REGION_TEMPLATE}\"\n  }}\n}}\n",
                bytes.len(),
                unix_to_iso(era_start),
                unix_to_iso(era_end),
                stations.len(),
                events.len(),
                windows.len()
            );
            match std::fs::File::create(&path).and_then(|mut f| f.write_all(manifest.as_bytes())) {
                Ok(()) => println!("manifest → {path}"),
                Err(err) => {
                    eprintln!("write {path} returned void: {err}");
                    std::process::exit(1);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_window() -> WindowData {
        WindowData {
            t0: 1_700_000_000.0,
            mag: 6.4,
            lat: 10.0,
            lon: 20.0,
            station: "ABK".to_string(),
            f: vec![(1_699_740_800.0, 50_000.0)],
            bz: vec![(1_699_740_803.0, -3.5)],
            region: vec![(1_699_700_000.0, 10.5, 20.5, 2.4)],
        }
    }

    struct Cursor<'a> {
        b: &'a [u8],
        p: usize,
    }
    impl<'a> Cursor<'a> {
        fn u8(&mut self) -> u8 {
            let v = self.b[self.p];
            self.p += 1;
            v
        }
        fn u32(&mut self) -> u32 {
            let s: [u8; 4] = self.b[self.p..self.p + 4].try_into().expect("4 bytes");
            self.p += 4;
            u32::from_le_bytes(s)
        }
        fn f64(&mut self) -> f64 {
            let s: [u8; 8] = self.b[self.p..self.p + 8].try_into().expect("8 bytes");
            self.p += 8;
            f64::from_le_bytes(s)
        }
    }

    #[test]
    fn pack_bin_carries_the_v2_window_contract() {
        let bytes = pack_bin(&[sample_window()]);
        let mut c = Cursor { b: &bytes, p: 0 };
        assert_eq!(c.u32(), BIN_MAGIC);
        assert_eq!(c.u32(), 2);
        assert_eq!(c.u32(), 1);
        assert_eq!(c.u8(), 0);
        assert_eq!(c.f64(), 1_700_000_000.0);
        assert_eq!(c.f64(), 6.4);
        assert_eq!(c.f64(), 10.0);
        assert_eq!(c.f64(), 20.0);
        assert_eq!(c.u32(), 1);
        assert_eq!(c.f64(), 1_699_740_800.0);
        assert_eq!(c.f64(), 50_000.0);
        assert_eq!(c.u32(), 1);
        assert_eq!(c.f64(), 1_699_740_803.0);
        assert_eq!(c.f64(), -3.5);
        assert_eq!(c.u32(), 1);
        assert_eq!(c.f64(), 1_699_700_000.0);
        assert_eq!(c.u32(), 0);
        assert_eq!(c.u32(), 0);
        assert_eq!(c.u32(), 0);
        assert_eq!(c.u32(), 0);
        assert_eq!(c.p, bytes.len());
    }

    #[test]
    fn iso_roundtrip_keeps_the_second() {
        let u = 1_699_740_800.0;
        let s = unix_to_iso(u);
        assert_eq!(iso_to_unix(&s), Some(u));
    }
}
