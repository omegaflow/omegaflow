use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use omegaflow::archivar::{JsonVal, fetch_raw, parse_json, scalar_of};
use omegaflow::sha256::sha256_hex;

const SWPC_MAG_URL: &str = "https://services.swpc.noaa.gov/json/rtsw/rtsw_mag_1m.json";
const STATION_HAPI_URL: &str =
    "https://imag-data.bgs.ac.uk/GIN_V1/hapi/data?id=abk/best-avail/PT1M/xyzf";
const STATION: &str = "ABK";
const RULE_VERSION: &str = "fruehwarn-echtzeit-v1";
const BZ_THRESHOLD_NT: f64 = -10.0;
const BZ_CONFIRM_MINUTES: i64 = 5;
const Z_MIN_MINUTES: i64 = 30;
const Z_MAX_MINUTES: i64 = 180;
const DBDT_LEVELS: [f64; 3] = [10.0, 35.0, 100.0];
const MINUTE_S: f64 = 60.0;
const STEP_TOL_S: f64 = 2.0;
const FILL_NT: f64 = 99999.0;

#[derive(Clone)]
struct LogEvent {
    kind: String,
    trigger_id: String,
    t0_unix: Option<i64>,
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn utc_iso(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let sod = unix.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn iso_to_unix(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, time) = s.split_once('T').or_else(|| s.split_once(' '))?;
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: i64 = dp.next()?.parse().ok()?;
    let d: i64 = dp.next()?.parse().ok()?;
    let t = time.split(['.', 'Z', 'z']).next()?;
    let mut tp = t.split(':');
    let hh: i64 = tp.next()?.parse().ok()?;
    let mm: i64 = tp.next()?.parse().ok()?;
    let a = (14 - m) / 12;
    let yy = y + 4800 - a;
    let jdn =
        d + (153 * (m + 12 * a - 3) + 2) / 5 + 365 * yy + yy / 4 - yy / 100 + yy / 400 - 32045;
    let base = (jdn - 2440588) * 86_400 + hh * 3600 + mm * 60;
    let Some(sec) = tp.next() else {
        return Some(base);
    };
    let ss: i64 = sec.parse().ok()?;
    Some(base + ss)
}

fn sealed_sheet_hash(path: &str) -> Result<String, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("{path} reads void: {e}"))?;
    let (head, body) = raw
        .split_once("-->\n")
        .ok_or_else(|| format!("{path}: header end missing"))?;
    if !head.contains("seal: sealed") {
        return Err(format!("{path}: sheet seal is not sealed"));
    }
    let expected = head
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("sha256:")
                .map(|v| v.trim().to_string())
        })
        .ok_or_else(|| format!("{path}: header sha256 missing"))?;
    let actual = sha256_hex(body.as_bytes());
    if actual != expected {
        return Err(format!(
            "{path}: sha256 {actual} differs from header {expected}"
        ));
    }
    Ok(actual)
}

fn parse_swpc_mag(text: &str) -> Option<Vec<(i64, f64)>> {
    let JsonVal::Arr(items) = parse_json(text)? else {
        return None;
    };
    let mut out = Vec::new();
    for item in items {
        let JsonVal::Obj(map) = item else {
            continue;
        };
        if !matches!(map.get("active"), Some(JsonVal::Bool(true))) {
            continue;
        }
        let Some(JsonVal::Str(ts)) = map.get("time_tag") else {
            continue;
        };
        let Some(t) = iso_to_unix(ts) else {
            continue;
        };
        let Some(bz) = map.get("bz_gsm").and_then(scalar_of) else {
            continue;
        };
        if !bz.is_finite() {
            continue;
        }
        out.push((t, bz));
    }
    out.sort_by_key(|&(t, _)| t);
    out.dedup_by_key(|row| row.0);
    Some(out)
}

fn parse_hapi_xyz(text: &str) -> Option<Vec<(f64, f64, f64, f64)>> {
    let JsonVal::Obj(map) = parse_json(text)? else {
        return None;
    };
    let JsonVal::Arr(rows) = map.get("data")? else {
        return None;
    };
    let mut samples = Vec::new();
    for row in rows {
        let JsonVal::Arr(cells) = row else {
            continue;
        };
        let Some(JsonVal::Str(ts)) = cells.first() else {
            continue;
        };
        let Some(t) = iso_to_unix(ts) else {
            continue;
        };
        let Some(JsonVal::Arr(vec)) = cells.get(1) else {
            continue;
        };
        let Some(x) = vec.first().and_then(scalar_of) else {
            continue;
        };
        let Some(y) = vec.get(1).and_then(scalar_of) else {
            continue;
        };
        let Some(z) = vec.get(2).and_then(scalar_of) else {
            continue;
        };
        samples.push((t as f64, x, y, z));
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(samples)
}

fn dbdt_series(samples: &[(f64, f64, f64, f64)]) -> Vec<(i64, f64)> {
    let mut out = Vec::new();
    for pair in samples.windows(2) {
        let (t0, x0, y0, z0) = pair[0];
        let (t1, x1, y1, z1) = pair[1];
        let values = [t0, x0, y0, z0, t1, x1, y1, z1];
        if values.iter().any(|v| !v.is_finite()) {
            continue;
        }
        if [x0, y0, z0, x1, y1, z1].iter().any(|v| *v == FILL_NT) {
            continue;
        }
        let dt = t1 - t0;
        if (MINUTE_S - STEP_TOL_S..=MINUTE_S + STEP_TOL_S).contains(&dt) {
            let dx = x1 - x0;
            let dy = y1 - y0;
            let dz = z1 - z0;
            let value = (dx * dx + dy * dy + dz * dz).sqrt();
            out.push((t1.round() as i64, value));
        }
    }
    out.sort_by_key(|&(t, _)| t);
    out
}

fn detect_triggers(series: &[(i64, f64)]) -> Vec<(i64, f64)> {
    let mut out = Vec::new();
    let mut armed = true;
    let mut run_start: Option<i64> = None;
    let mut run_len: i64 = 0;
    let mut prev: Option<(i64, f64)> = None;
    for &(t, bz) in series {
        let contiguous = match prev {
            Some((pt, _)) => {
                let dt = (t - pt).abs();
                (58..=62).contains(&dt)
            }
            None => false,
        };
        if bz <= BZ_THRESHOLD_NT {
            if contiguous && run_start.is_some() {
                run_len += 1;
            } else {
                run_start = Some(t);
                run_len = 1;
            }
            if armed && run_len >= BZ_CONFIRM_MINUTES {
                if let Some(start) = run_start {
                    out.push((start, bz));
                }
                armed = false;
            }
        } else {
            armed = true;
            run_start = None;
            run_len = 0;
        }
        prev = Some((t, bz));
    }
    out
}

fn read_log(path: &Path) -> Result<Vec<LogEvent>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{} reads void: {e}", path.display())),
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Some(kind) = extract_str(line, "kind") else {
            continue;
        };
        let Some(trigger_id) = extract_str(line, "trigger_id") else {
            continue;
        };
        let t0_unix = extract_i64(line, "t0_unix");
        out.push(LogEvent {
            kind,
            trigger_id,
            t0_unix,
        });
    }
    Ok(out)
}

fn extract_str(line: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let start = line.find(&pat)? + pat.len();
    let rest = &line[start..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}

fn extract_i64(line: &str, key: &str) -> Option<i64> {
    let pat = format!("\"{key}\":");
    let start = line.find(&pat)? + pat.len();
    let rest = &line[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn append_line(path: &Path, line: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("{} opens void: {e}", path.display()))?;
    writeln!(file, "{line}").map_err(|e| format!("{} writes void: {e}", path.display()))?;
    file.flush()
        .map_err(|e| format!("{} flushes void: {e}", path.display()))
}

fn emit_trigger(
    log: &Path,
    seen: &mut HashSet<String>,
    sheet_sha: &str,
    t0: i64,
    bz: f64,
    issued_at: i64,
    source: &str,
) -> Result<(), String> {
    let trigger_id = format!("{STATION}-{t0}");
    if !seen.insert(trigger_id.clone()) {
        return Ok(());
    }
    let line = format!(
        "{{\"kind\":\"trigger\",\"rule_version\":\"{}\",\"sheet_sha256\":\"{}\",\"trigger_id\":\"{}\",\"station\":\"{}\",\"t0_unix\":{},\"t0_utc\":\"{}\",\"bz_gsm_nt\":{:.3},\"confirm_minutes\":{},\"issued_at_unix\":{},\"issued_at_utc\":\"{}\",\"source\":\"{}\"}}",
        json_escape(RULE_VERSION),
        json_escape(sheet_sha),
        json_escape(&trigger_id),
        json_escape(STATION),
        t0,
        utc_iso(t0),
        bz,
        BZ_CONFIRM_MINUTES,
        issued_at,
        utc_iso(issued_at),
        json_escape(source),
    );
    append_line(log, &line)
}

fn emit_outcome(
    log: &Path,
    outcomes: &mut HashSet<String>,
    sheet_sha: &str,
    trigger_id: &str,
    t0: i64,
    series: &BTreeMap<i64, f64>,
    source: &str,
) -> Result<bool, String> {
    if outcomes.contains(trigger_id) {
        return Ok(false);
    }
    let mut expected = Vec::new();
    for minute in Z_MIN_MINUTES..=Z_MAX_MINUTES {
        expected.push(t0 + minute * 60);
    }
    let complete = expected.iter().all(|t| series.contains_key(t));
    if !complete {
        return Ok(false);
    }
    let mut max_value = 0.0_f64;
    for t in &expected {
        if let Some(v) = series.get(t) {
            if *v > max_value {
                max_value = *v;
            }
        }
    }
    let mut levels = Vec::new();
    for level in DBDT_LEVELS {
        let mut first_offset: Option<i64> = None;
        let mut first_unix: Option<i64> = None;
        for minute in Z_MIN_MINUTES..=Z_MAX_MINUTES {
            let t = t0 + minute * 60;
            let hit = series.get(&t).is_some_and(|v| *v >= level);
            if hit {
                first_offset = Some(minute);
                first_unix = Some(t);
                break;
            }
        }
        let offset_json = match first_offset {
            Some(v) => v.to_string(),
            None => "null".to_string(),
        };
        let unix_json = match first_unix {
            Some(v) => v.to_string(),
            None => "null".to_string(),
        };
        levels.push(format!(
            "{{\"level_nt_per_min\":{:.1},\"hit\":{},\"first_hit_offset_min\":{},\"first_hit_unix\":{}}}",
            level,
            first_offset.is_some(),
            offset_json,
            unix_json
        ));
    }
    let line = format!(
        "{{\"kind\":\"outcome\",\"rule_version\":\"{}\",\"sheet_sha256\":\"{}\",\"trigger_id\":\"{}\",\"station\":\"{}\",\"t0_unix\":{},\"t0_utc\":\"{}\",\"window_start_unix\":{},\"window_end_unix\":{},\"samples_expected\":{},\"samples_present\":{},\"max_dbdt_nt_per_min\":{:.3},\"levels\":[{}],\"source\":\"{}\"}}",
        json_escape(RULE_VERSION),
        json_escape(sheet_sha),
        json_escape(trigger_id),
        json_escape(STATION),
        t0,
        utc_iso(t0),
        t0 + Z_MIN_MINUTES * 60,
        t0 + Z_MAX_MINUTES * 60,
        expected.len(),
        expected.iter().filter(|t| series.contains_key(t)).count(),
        max_value,
        levels.join(","),
        json_escape(source),
    );
    append_line(log, &line)?;
    outcomes.insert(trigger_id.to_string());
    Ok(true)
}

fn station_window_url(t0: i64) -> String {
    let start = utc_iso(t0 + (Z_MIN_MINUTES - 2) * 60);
    let stop = utc_iso(t0 + (Z_MAX_MINUTES + 1) * 60);
    format!("{STATION_HAPI_URL}&time.min={start}&time.max={stop}&format=json")
}

fn run_replay(log: &Path, sheet_sha: &str, swpc_path: &str, hapi_path: &str) -> Result<(), String> {
    let swpc_text =
        fs::read_to_string(swpc_path).map_err(|e| format!("{swpc_path} reads void: {e}"))?;
    let hapi_text =
        fs::read_to_string(hapi_path).map_err(|e| format!("{hapi_path} reads void: {e}"))?;
    let swpc = parse_swpc_mag(&swpc_text)
        .ok_or_else(|| format!("{swpc_path}: no SWPC magnetometer JSON"))?;
    let samples =
        parse_hapi_xyz(&hapi_text).ok_or_else(|| format!("{hapi_path}: no HAPI XYZ JSON"))?;
    let triggers = detect_triggers(&swpc);
    let series_vec = dbdt_series(&samples);
    let mut series = BTreeMap::new();
    for (t, v) in series_vec {
        let entry = series.entry(t).or_insert(v);
        if v > *entry {
            *entry = v;
        }
    }
    let events = read_log(log)?;
    let mut seen: HashSet<String> = events
        .iter()
        .filter(|e| e.kind == "trigger")
        .map(|e| e.trigger_id.clone())
        .collect();
    let mut outcomes: HashSet<String> = events
        .iter()
        .filter(|e| e.kind == "outcome")
        .map(|e| e.trigger_id.clone())
        .collect();
    let source = format!("replay_swpc:{swpc_path}");
    for (t0, bz) in triggers {
        let issued_at = t0 + (BZ_CONFIRM_MINUTES - 1) * 60;
        emit_trigger(log, &mut seen, sheet_sha, t0, bz, issued_at, &source)?;
        let trigger_id = format!("{STATION}-{t0}");
        emit_outcome(
            log,
            &mut outcomes,
            sheet_sha,
            &trigger_id,
            t0,
            &series,
            &format!("replay_hapi:{hapi_path}"),
        )?;
    }
    Ok(())
}

fn run_live(log: &Path, sheet_sha: &str) -> Result<(), String> {
    let swpc_text = fetch_raw(SWPC_MAG_URL, None, &[])
        .ok_or_else(|| format!("{SWPC_MAG_URL} fetch void — pending"))?;
    let swpc = parse_swpc_mag(&swpc_text)
        .ok_or_else(|| format!("{SWPC_MAG_URL}: no SWPC magnetometer JSON"))?;
    let now = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => return Err("system clock before UNIX_EPOCH".to_string()),
    };
    let events = read_log(log)?;
    let mut seen: HashSet<String> = events
        .iter()
        .filter(|e| e.kind == "trigger")
        .map(|e| e.trigger_id.clone())
        .collect();
    let mut outcomes: HashSet<String> = events
        .iter()
        .filter(|e| e.kind == "outcome")
        .map(|e| e.trigger_id.clone())
        .collect();
    for (t0, bz) in detect_triggers(&swpc) {
        emit_trigger(log, &mut seen, sheet_sha, t0, bz, now, SWPC_MAG_URL)?;
    }
    let pending: Vec<&LogEvent> = events
        .iter()
        .filter(|e| e.kind == "trigger" && !outcomes.contains(&e.trigger_id))
        .collect();
    for event in pending {
        let Some(t0) = event.t0_unix else {
            continue;
        };
        if now < t0 + Z_MAX_MINUTES * 60 {
            continue;
        }
        let url = station_window_url(t0);
        let Some(body) = fetch_raw(&url, None, &[]) else {
            eprintln!("{}: station fetch void — pending", event.trigger_id);
            continue;
        };
        let Some(samples) = parse_hapi_xyz(&body) else {
            eprintln!("{}: station JSON pending", event.trigger_id);
            continue;
        };
        let mut series = BTreeMap::new();
        for (t, v) in dbdt_series(&samples) {
            let entry = series.entry(t).or_insert(v);
            if v > *entry {
                *entry = v;
            }
        }
        if emit_outcome(
            log,
            &mut outcomes,
            sheet_sha,
            &event.trigger_id,
            t0,
            &series,
            &url,
        )? {
            println!("{}: outcome recorded", event.trigger_id);
        } else {
            println!("{}: outcome pending (teil_datensatz)", event.trigger_id);
        }
    }
    Ok(())
}

fn outcome_levels(line: &str) -> Option<Vec<(f64, bool, Option<i64>)>> {
    let mut out = Vec::new();
    for level in DBDT_LEVELS {
        let pat = format!("\"level_nt_per_min\":{:.1}", level);
        let start = line.find(&pat)?;
        let rest = &line[start..];
        let hit = if rest.find("\"hit\":true").is_some() {
            true
        } else if rest.find("\"hit\":false").is_some() {
            false
        } else {
            return None;
        };
        let offset = match rest.find("\"first_hit_offset_min\":") {
            Some(pos) => {
                let tail = &rest[pos + "\"first_hit_offset_min\":".len()..];
                if tail.starts_with("null") {
                    None
                } else {
                    let end = tail
                        .find(|c: char| !c.is_ascii_digit() && c != '-')
                        .unwrap_or(tail.len());
                    tail[..end].parse::<i64>().ok()
                }
            }
            None => None,
        };
        out.push((level, hit, offset));
    }
    Some(out)
}

fn run_report(log: &Path) -> Result<(), String> {
    let events = read_log(log)?;
    let triggers: HashSet<String> = events
        .iter()
        .filter(|e| e.kind == "trigger")
        .map(|e| e.trigger_id.clone())
        .collect();
    let outcomes: HashSet<String> = events
        .iter()
        .filter(|e| e.kind == "outcome")
        .map(|e| e.trigger_id.clone())
        .collect();
    let text = match fs::read_to_string(log) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{} reads void: {e}", log.display())),
    };
    let mut totals = BTreeMap::new();
    for line in text.lines() {
        if !line.contains("\"kind\":\"outcome\"") {
            continue;
        }
        let Some(levels) = outcome_levels(line) else {
            continue;
        };
        for (level, hit, offset) in levels {
            let entry = totals
                .entry(level.to_string())
                .or_insert((0usize, 0usize, Vec::new()));
            if hit {
                entry.0 += 1;
                if let Some(v) = offset {
                    entry.2.push(v);
                }
            } else {
                entry.1 += 1;
            }
        }
    }
    println!(
        "fruehwarn_echtzeit report | triggers={} outcomes={} pending={}",
        triggers.len(),
        outcomes.len(),
        triggers.len().saturating_sub(outcomes.len())
    );
    for (level, (hits, misses, mut offsets)) in totals {
        offsets.sort();
        let complete = hits + misses;
        let median = if offsets.is_empty() {
            "pending".to_string()
        } else {
            format!("{:.0} min", offsets[offsets.len() / 2] as f64)
        };
        let hit_rate = if complete == 0 {
            "pending".to_string()
        } else {
            format!("{:.3}", hits as f64 / complete as f64)
        };
        let false_alarm = if complete == 0 {
            "pending".to_string()
        } else {
            format!("{:.3}", misses as f64 / complete as f64)
        };
        println!(
            "level {level} nT/min | complete={complete} hits={hits} misses={misses} | hit_rate={hit_rate} false_alarm_ratio={false_alarm} | median_lead={median}"
        );
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        let mode = arg_after(&args, "--mode")
            .ok_or_else(|| "--mode live|replay|report missing".to_string())?;
        let sheet = arg_after(&args, "--sheet")
            .ok_or_else(|| "--sheet <sealed sheet> missing".to_string())?;
        let log =
            arg_after(&args, "--log").ok_or_else(|| "--log <jsonl path> missing".to_string())?;
        let sheet_sha = sealed_sheet_hash(sheet)?;
        let log_path = Path::new(log);
        match mode {
            "live" => run_live(log_path, &sheet_sha),
            "replay" => {
                let swpc = arg_after(&args, "--swpc-mag")
                    .ok_or_else(|| "--swpc-mag <json> missing".to_string())?;
                let hapi = arg_after(&args, "--station-hapi")
                    .ok_or_else(|| "--station-hapi <json> missing".to_string())?;
                run_replay(log_path, &sheet_sha, swpc, hapi)
            }
            "report" => run_report(log_path),
            other => Err(format!("unknown mode {other}")),
        }
    })();
    if let Err(err) = result {
        eprintln!("fruehwarn_echtzeit: {err}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_requires_five_minutes_and_rearms() {
        let base = 1_700_000_000i64;
        let mut series = Vec::new();
        for i in 0..5 {
            series.push((base + i * 60, -11.0));
        }
        series.push((base + 5 * 60, 0.0));
        for i in 6..11 {
            series.push((base + i * 60, -12.0));
        }
        let triggers = detect_triggers(&series);
        assert_eq!(triggers.len(), 2);
        assert_eq!(triggers[0].0, base);
        assert_eq!(triggers[1].0, base + 6 * 60);
    }

    #[test]
    fn swpc_parser_keeps_only_active_bz_gsm() {
        let text = r#"[{"time_tag":"2026-12-25T03:44:00","active":true,"bz_gsm":-11.5},{"time_tag":"2026-12-25T03:43:00","active":false,"bz_gsm":-20.0}]"#;
        let rows = parse_swpc_mag(text).expect("swpc parses");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, -11.5);
    }

    #[test]
    fn dbdt_series_uses_consecutive_xyz_pairs() {
        let samples = vec![
            (0.0, 0.0, 0.0, 0.0),
            (60.0, 3.0, 4.0, 0.0),
            (120.0, 3.0, 4.0, 0.0),
            (180.0, 3.0, 4.0, 5.0),
        ];
        let series = dbdt_series(&samples);
        assert_eq!(series.len(), 3);
        assert!((series[0].1 - 5.0).abs() < 1e-12);
        assert!((series[2].1 - 5.0).abs() < 1e-12);
    }
}
