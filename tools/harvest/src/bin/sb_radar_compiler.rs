use omegaflow::archivar::json::{JsonVal, parse_json};
use omegaflow::archivar::lsk::days_from_civil;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::{LeapSeconds, embedded_lsk};
use omegaflow::cdn::keep_local;

const BASE: &str = "https://ssd-api.jpl.nasa.gov/sb_radar.api";
const NETLOC: &str = "ssd-api.jpl.nasa.gov";
const ASSET: &str = "sb_radar.json";
const FORMAT: &str = "sb_radar";
const COMPILER: &str = "tools/harvest/src/bin/sb_radar_compiler.rs";
const MICROSECONDS: f64 = 1.0e-6;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn positional(args: &[String]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--params" || args[i] == "--emit" {
            i += 2;
            continue;
        }
        if !args[i].starts_with('-') {
            return Some(args[i].clone());
        }
        i += 1;
    }
    None
}

fn scalar_text(v: &JsonVal) -> Option<String> {
    match v {
        JsonVal::Str(s) => Some(s.clone()),
        JsonVal::Num(n) => Some(format!("{n}")),
        JsonVal::Bool(b) => Some(b.to_string()),
        JsonVal::Null => None,
        JsonVal::Arr(_) | JsonVal::Obj(_) => None,
    }
}

fn field_index(fields: &[String], name: &str) -> Option<usize> {
    fields.iter().position(|f| f == name)
}

fn cell_at<'a>(cells: &'a [JsonVal], fields: &[String], name: &str) -> Option<&'a JsonVal> {
    cells.get(field_index(fields, name)?)
}

fn parse_epoch_utc(stamp: &str) -> Option<f64> {
    let (date, time) = stamp.split_once(' ')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    let mut t = time.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let minute: i64 = t.next()?.parse().ok()?;
    let second: f64 = t.next()?.parse().ok()?;
    let days = days_from_civil(year, month, day)?;
    Some(days as f64 * 86400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0 + second)
}

fn delay_record(cells: &[JsonVal], fields: &[String], lsk: &LeapSeconds) -> Option<(f64, f64)> {
    let units = cell_at(cells, fields, "units").and_then(scalar_text)?;
    if units != "us" {
        return None;
    }
    let value_us: f64 = cell_at(cells, fields, "value")
        .and_then(scalar_text)?
        .parse()
        .ok()?;
    if !value_us.is_finite() || value_us <= 0.0 {
        return None;
    }
    let epoch_utc = cell_at(cells, fields, "epoch").and_then(scalar_text)?;
    let epoch_tdb = lsk.unix_to_tdb(parse_epoch_utc(&epoch_utc)?)?;
    Some((epoch_tdb, value_us * MICROSECONDS))
}

fn delay_rows(data: &[JsonVal], fields: &[String], lsk: &LeapSeconds) -> Vec<(f64, f64)> {
    let mut rows = Vec::new();
    for row in data {
        let JsonVal::Arr(cells) = row else {
            continue;
        };
        if let Some(rec) = delay_record(cells, fields, lsk) {
            rows.push(rec);
        }
    }
    rows
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!(
            "usage: sb_radar_compiler <query> | --params <k=v&k=v> [--inspect] [--emit <path>|delay]"
        );
        eprintln!("  --params <k=v&k=v> the URL query string appended to {BASE}");
        eprintln!("  --inspect          print the response field names and stop");
        eprintln!("  --emit <path>      write the raw JSON response (units us)");
        eprintln!("  --emit delay       the same, to data/{NETLOC}/{ASSET}");
        eprintln!(
            "  without --emit the compiler prints field=value rows only and writes no raw JSON"
        );
        std::process::exit(2);
    }
    let inspect = args.iter().any(|a| a == "--inspect");
    let emit = args.iter().any(|a| a == "--emit");
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let url = match arg_value(&args, "--params") {
        Some(p) if !p.is_empty() => format!("{BASE}?{p}"),
        _ => match positional(&args) {
            Some(p) => format!("{BASE}?{p}"),
            None => BASE.to_string(),
        },
    };
    let Some(body) = omegaflow::archivar::fetch_raw(&url, None, &[]) else {
        eprintln!("{url} fetch void — no row is printed (0 honored)");
        std::process::exit(1);
    };
    let Some(JsonVal::Obj(root)) = parse_json(&body) else {
        eprintln!("{url} carries no JSON object — no row is printed");
        std::process::exit(1);
    };
    let fields: Vec<String> = match root.get("fields") {
        Some(JsonVal::Arr(arr)) => arr
            .iter()
            .filter_map(|v| match v {
                JsonVal::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => {
            eprintln!("{url} carries no fields array — no row is printed");
            std::process::exit(1);
        }
    };
    if inspect {
        for field in &fields {
            println!("{field}");
        }
        std::process::exit(0);
    }
    let data = match root.get("data") {
        Some(JsonVal::Arr(arr)) => arr,
        _ => {
            eprintln!("{url} carries no data array — no row is printed");
            std::process::exit(1);
        }
    };
    if emit {
        let out = match arg_value(&args, "--emit").as_deref() {
            None | Some("delay") => format!("data/{NETLOC}/{ASSET}"),
            Some(path) => path.to_string(),
        };
        if std::path::Path::new(&out)
            .extension()
            .is_some_and(|e| e == "bin")
        {
            eprintln!("sb_radar_compiler: {out}: a .bin derivative is refused; write the raw JSON");
            std::process::exit(1);
        }
        let lsk = match embedded_lsk() {
            Some(lsk) => lsk,
            None => {
                eprintln!("sb_radar_compiler: embedded leap-second table unread");
                std::process::exit(1);
            }
        };
        let rows = delay_rows(data, &fields, &lsk);
        if rows.is_empty() {
            eprintln!("sb_radar_compiler: no delay row carries a positive value — 0 honored");
            std::process::exit(1);
        }
        if let Some(parent) = std::path::Path::new(&out).parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    eprintln!("sb_radar_compiler: create {out} void: {e}");
                    std::process::exit(1);
                }
            }
        }
        if let Err(e) = std::fs::write(&out, &body) {
            eprintln!("sb_radar_compiler: write {out} void: {e}");
            std::process::exit(1);
        }
        let digest = sha256_hex(body.as_bytes());
        eprintln!(
            "{out}: {} delay rows, {} raw JSON bytes, sha256 {digest}",
            rows.len(),
            body.len()
        );
        if ci_mode && !keep_local(NETLOC, &out) {
            eprintln!("sb_radar_compiler: {out} upload void — the asset stays local");
            std::process::exit(1);
        }
        println!("url local/{NETLOC}/{ASSET}");
        println!("origin {url}");
        println!("compiler {COMPILER}");
        println!("format {FORMAT}");
        println!("sha256 {digest}");
        std::process::exit(0);
    }
    let mut rows = 0usize;
    for row in data {
        let JsonVal::Arr(cells) = row else {
            continue;
        };
        let mut parts: Vec<String> = Vec::new();
        for (i, field) in fields.iter().enumerate() {
            if let Some(cell) = cells.get(i).and_then(scalar_text) {
                parts.push(format!("{field}={cell}"));
            }
        }
        println!("{}", parts.join(" "));
        rows += 1;
    }
    println!("sb_radar_compiler: {rows} rows, {} fields", fields.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_row(body: &str) -> (Vec<String>, Vec<JsonVal>) {
        let JsonVal::Obj(root) = parse_json(body).expect("the fixture parses") else {
            panic!("the fixture carries a JSON object");
        };
        let fields = match root.get("fields") {
            Some(JsonVal::Arr(arr)) => arr
                .iter()
                .filter_map(|v| match v {
                    JsonVal::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            _ => panic!("the fixture carries the fields array"),
        };
        let data = match root.get("data") {
            Some(JsonVal::Arr(arr)) => arr,
            _ => panic!("the fixture carries the data array"),
        };
        let JsonVal::Arr(cells) = &data[0] else {
            panic!("the fixture row is an array");
        };
        (fields, cells.clone())
    }

    #[test]
    fn a_delay_row_reads_epoch_and_microseconds() {
        let lsk = embedded_lsk().expect("the embedded lsk reads");
        let delay = r#"{"fields":["des","epoch","value","sigma","units","freq","rcvr","xmit","bp"],"data":[["6489","2003-05-27 09:18:00","103183685.","0.300","us","2380","-1","-1","C"]]}"#;
        let (fields, cells) = first_row(delay);
        let (tdb, seconds) = delay_record(&cells, &fields, &lsk).expect("the delay row reads");
        assert!((seconds - 103.183685).abs() < 1e-9);
        let epoch = lsk
            .unix_to_tdb(parse_epoch_utc("2003-05-27 09:18:00").unwrap())
            .unwrap();
        assert!((tdb - epoch).abs() < 1e-9);
        let rows = delay_rows(
            &match parse_json(delay) {
                Some(JsonVal::Obj(root)) => match root.get("data") {
                    Some(JsonVal::Arr(a)) => a.clone(),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            },
            &fields,
            &lsk,
        );
        assert_eq!(rows.len(), 1);
        assert!((rows[0].1 - 103.183685).abs() < 1e-9);

        let absent =
            r#"{"fields":["epoch","value","units"],"data":[["2003-05-27 09:18:00","","us"]]}"#;
        let (fields, cells) = first_row(absent);
        assert!(delay_record(&cells, &fields, &lsk).is_none());

        let nonpositive =
            r#"{"fields":["epoch","value","units"],"data":[["2003-05-27 09:18:00","-3.0","us"]]}"#;
        let (fields, cells) = first_row(nonpositive);
        assert!(delay_record(&cells, &fields, &lsk).is_none());
    }
}
