use std::collections::{HashMap, HashSet};
use std::time::Duration;

use omegaflow::archivar::{
    JsonVal, fetch_raw_bytes_headers, jpath_val, load_env, parse_json, scalar_of,
};
use omegaflow::cdn::upload_release;

const USAGE: &str = "usage: station_fanout_compiler --url <template> --stations-url <url> --stations-path <path> --stations-id <field> --items-path <path> --out <file> [--stations-lat <field>] [--stations-lon <field>] [--header 'Name: value']... [--fanout <n>] [--fanout-delay <secs>] [--netloc <host>] [--ci-mode]\n\
Fetches the station list, fetches each station JSON body with {station} substituted, and writes one combined JSON object that keeps the block reader's array path intact.";

#[derive(Clone)]
struct Station {
    id: String,
    lat: Option<f64>,
    lon: Option<f64>,
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn arg_values(args: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < args.len() {
        if args[i] == name {
            out.push(args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

fn host_of(url: &str) -> String {
    let Some(rest) = url.split("://").nth(1) else {
        return String::new();
    };
    let Some(host) = rest.split(['/', '?']).next() else {
        return String::new();
    };
    match host.strip_prefix("www.") {
        Some(stripped) => stripped.to_string(),
        None => host.to_string(),
    }
}

fn resolve_template(template: &str, env: &HashMap<String, String>) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        let Some(end) = rest.find('}') else {
            return Err(format!("unclosed marker in {template}"));
        };
        let key = &rest[..end];
        let upper = key.to_uppercase();
        match env.get(key).or_else(|| env.get(&upper)) {
            Some(value) if !value.is_empty() => out.push_str(value),
            _ => return Err(format!("secret {{{key}}} absent — pending")),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn parse_headers(args: &[String], env: &HashMap<String, String>) -> Result<Vec<(String, String)>, String> {
    let mut headers = Vec::new();
    for raw in arg_values(args, "--header") {
        let (name, value) = match raw.split_once(':') {
            Some((name, value)) => (name.trim(), value.trim()),
            None => {
                let mut parts = raw.splitn(2, char::is_whitespace);
                let name = match parts.next() {
                    Some(part) => part.trim(),
                    None => "",
                };
                let value = match parts.next() {
                    Some(part) => part.trim(),
                    None => "",
                };
                (name, value)
            }
        };
        if name.is_empty() || value.is_empty() {
            return Err(format!("--header '{raw}': name or value absent"));
        }
        let resolved = resolve_template(value, env)
            .map_err(|msg| format!("--header {name}: {msg}"))?;
        headers.push((name.to_string(), resolved));
    }
    Ok(headers)
}

fn fetch_json(url: &str, headers: &[(String, String)]) -> Result<JsonVal, String> {
    let bytes = fetch_raw_bytes_headers(url, headers)
        .ok_or_else(|| format!("{url}: fetch void"))?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| format!("{url}: body is not utf-8 — absent"))?;
    parse_json(text).ok_or_else(|| format!("{url}: JSON parse void"))
}

fn json_id(value: &JsonVal) -> Option<String> {
    match value {
        JsonVal::Str(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        JsonVal::Num(n) if n.is_finite() => Some(format!("{n}")),
        _ => None,
    }
}

fn parse_stations(
    root: &JsonVal,
    path: &str,
    id_field: &str,
    lat_field: &str,
    lon_field: &str,
) -> Result<(Vec<Station>, usize), String> {
    let Some(JsonVal::Arr(items)) = jpath_val(root, path) else {
        return Err(format!("stations_path '{path}' carries no array"));
    };
    let mut stations = Vec::new();
    let mut seen = HashSet::new();
    let mut skipped = 0usize;
    for item in items {
        let Some(id) = jpath_val(item, id_field).and_then(json_id) else {
            skipped += 1;
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let lat = if lat_field.is_empty() {
            None
        } else {
            jpath_val(item, lat_field)
                .and_then(scalar_of)
                .filter(|v| v.is_finite() && (-90.0..=90.0).contains(v))
        };
        let lon = if lon_field.is_empty() {
            None
        } else {
            jpath_val(item, lon_field)
                .and_then(scalar_of)
                .filter(|v| v.is_finite() && (-180.0..=180.0).contains(v))
        };
        stations.push(Station { id, lat, lon });
    }
    if stations.is_empty() {
        return Err(format!("stations_path '{path}' carries no station id"));
    }
    Ok((stations, skipped))
}

fn station_meta(station: &Station) -> JsonVal {
    let mut map: HashMap<String, JsonVal> = HashMap::new();
    map.insert("id".to_string(), JsonVal::Str(station.id.clone()));
    if let Some(lat) = station.lat {
        map.insert("lat".to_string(), JsonVal::Num(lat));
    }
    if let Some(lon) = station.lon {
        map.insert("lon".to_string(), JsonVal::Num(lon));
    }
    JsonVal::Obj(map)
}

fn annotate_row(item: &JsonVal, station_id: &str) -> JsonVal {
    match item {
        JsonVal::Obj(map) => {
            let mut out = map.clone();
            if !out.contains_key("station") && !out.contains_key("sourceId") {
                out.insert(
                    "station".to_string(),
                    JsonVal::Str(station_id.to_string()),
                );
            }
            JsonVal::Obj(out)
        }
        other => other.clone(),
    }
}

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_json(val: &JsonVal, out: &mut String) -> Result<(), String> {
    match val {
        JsonVal::Null => out.push_str("null"),
        JsonVal::Bool(true) => out.push_str("true"),
        JsonVal::Bool(false) => out.push_str("false"),
        JsonVal::Num(n) => {
            if !n.is_finite() {
                return Err("non-finite number in body — combined JSON stays unwritten".to_string());
            }
            out.push_str(&format!("{n}"));
        }
        JsonVal::Str(s) => write_json_string(s, out),
        JsonVal::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(item, out)?;
            }
            out.push(']');
        }
        JsonVal::Obj(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_string(key, out);
                out.push(':');
                if let Some(value) = map.get(*key) {
                    write_json(value, out)?;
                }
            }
            out.push('}');
        }
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let Some(url_template) = arg_value(args, "--url") else {
        return Err("--url absent — the call names no per-station URL".to_string());
    };
    if !url_template.contains("{station}") {
        return Err("--url carries no {station} marker — one station per body is the contract".to_string());
    }
    let Some(raw_stations_url) = arg_value(args, "--stations-url")
        .or_else(|| arg_value(args, "--stations"))
    else {
        return Err("--stations-url absent — the call names no station list".to_string());
    };
    let Some(stations_path) = arg_value(args, "--stations-path") else {
        return Err("--stations-path absent".to_string());
    };
    let Some(stations_id) = arg_value(args, "--stations-id") else {
        return Err("--stations-id absent".to_string());
    };
    let Some(items_path) = arg_value(args, "--items-path") else {
        return Err("--items-path absent".to_string());
    };
    if items_path.is_empty() || items_path.contains('.') {
        return Err(format!(
            "--items-path '{items_path}': one top-level array key is required"
        ));
    }
    let Some(out) = arg_value(args, "--out") else {
        return Err("--out absent".to_string());
    };
    if let Some(format) = arg_value(args, "--format")
        && format != "json"
    {
        return Err(format!("--format {format}: the combined body is json"));
    }
    let stations_lat = match arg_value(args, "--stations-lat") {
        Some(value) => value,
        None => String::new(),
    };
    let stations_lon = match arg_value(args, "--stations-lon") {
        Some(value) => value,
        None => String::new(),
    };
    let env = load_env();
    let headers = parse_headers(args, &env)?;
    let stations_url = resolve_template(&raw_stations_url, &env)
        .map_err(|msg| format!("stations URL: {msg}"))?;

    run_with(
        args,
        &stations_url,
        &url_template,
        &stations_path,
        &stations_id,
        &stations_lat,
        &stations_lon,
        &items_path,
        &out,
        &headers,
        &env,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_with(
    args: &[String],
    stations_url: &str,
    url_template: &str,
    stations_path: &str,
    stations_id: &str,
    stations_lat: &str,
    stations_lon: &str,
    items_path: &str,
    out: &str,
    headers: &[(String, String)],
    env: &HashMap<String, String>,
) -> Result<(), String> {
    let cap = match arg_value(args, "--fanout").or_else(|| arg_value(args, "--limit")) {
        Some(raw) => {
            let value: usize = raw
                .parse()
                .map_err(|_| format!("--fanout {raw}: not a positive integer"))?;
            if value == 0 {
                return Err(format!("--fanout {raw}: carries no positive bound"));
            }
            Some(value)
        }
        None => None,
    };
    let delay = match arg_value(args, "--fanout-delay") {
        Some(raw) => raw
            .parse::<u64>()
            .map_err(|_| format!("--fanout-delay {raw}: not a non-negative integer"))?,
        None => 0u64,
    };

    let stations_json = fetch_json(stations_url, headers)
        .map_err(|msg| format!("stations list: {msg}"))?;
    let (mut stations, skipped) = parse_stations(
        &stations_json,
        stations_path,
        stations_id,
        stations_lat,
        stations_lon,
    )?;
    if skipped > 0 {
        eprintln!(
            "station_fanout_compiler: {skipped} station entries carry no {stations_id} — skipped"
        );
    }
    if let Some(limit) = cap
        && stations.len() > limit
    {
        eprintln!(
            "station_fanout_compiler: fanout cap {limit} takes the first {limit} of {} stations in station-list order (no receiver center offline)",
            stations.len()
        );
        stations.truncate(limit);
    }
    let selected = stations.len();
    eprintln!("station_fanout_compiler: {selected} stations in the fanout");

    let mut combined_items: Vec<JsonVal> = Vec::new();
    let mut fetched_meta: Vec<JsonVal> = Vec::new();
    let mut void_stations = 0usize;
    let mut empty_stations = 0usize;
    let mut processed = 0usize;
    for station in &stations {
        if processed > 0 && processed % 3 == 0 && delay > 0 {
            std::thread::sleep(Duration::from_secs(delay));
        }
        processed += 1;
        let url = resolve_template(&url_template.replace("{station}", &station.id), env)
            .map_err(|msg| format!("station {}: {msg}", station.id))?;
        let body = match fetch_json(&url, headers) {
            Ok(value) => value,
            Err(msg) => {
                void_stations += 1;
                eprintln!("station {}: {msg} — skipped", station.id);
                continue;
            }
        };
        let Some(JsonVal::Arr(items)) = jpath_val(&body, items_path) else {
            void_stations += 1;
            eprintln!(
                "station {}: items_path '{items_path}' carries no array — skipped",
                station.id
            );
            continue;
        };
        if items.is_empty() {
            empty_stations += 1;
        }
        for item in items {
            combined_items.push(annotate_row(item, &station.id));
        }
        fetched_meta.push(station_meta(station));
    }

    if void_stations > 0 || empty_stations > 0 {
        eprintln!(
            "station_fanout_compiler: {} of {selected} stations returned void, {} carried an empty {items_path}",
            void_stations, empty_stations
        );
    }
    if combined_items.is_empty() {
        return Err(format!(
            "no station body carried an item in '{items_path}' — the combined JSON stays unwritten (0 honored)"
        ));
    }

    let item_count = combined_items.len();
    let station_count = fetched_meta.len();
    let mut root: HashMap<String, JsonVal> = HashMap::new();
    root.insert("stations".to_string(), JsonVal::Arr(fetched_meta));
    root.insert(items_path.to_string(), JsonVal::Arr(combined_items));
    let root = JsonVal::Obj(root);
    let mut text = String::new();
    write_json(&root, &mut text)?;
    if parse_json(&text).is_none() {
        return Err("combined JSON does not parse back — the asset stays unwritten".to_string());
    }
    if let Some(parent) = std::path::Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create {} void: {e}", parent.display()))?;
    }
    std::fs::write(out, text.as_bytes())
        .map_err(|e| format!("write {out} void: {e}"))?;
    eprintln!(
        "station_fanout_compiler: {station_count} stations fetched, {item_count} items, {} B → {out}",
        text.len()
    );
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    if ci_mode {
        let netloc = match arg_value(args, "--netloc") {
            Some(value) => value,
            None => host_of(url_template),
        };
        if netloc.is_empty() {
            return Err("--netloc absent and URL carries no host — upload stays void".to_string());
        }
        if !upload_release(&netloc, out) {
            return Err(format!("{out}: CDN upload returned void"));
        }
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("station_fanout_compiler: {msg}");
        std::process::exit(1);
    }
}
