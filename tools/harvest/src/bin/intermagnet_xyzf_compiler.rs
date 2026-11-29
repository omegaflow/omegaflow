use std::env;
use std::fs;

use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::json::{parse_json, JsonVal};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn required(args: &[String], name: &str) -> String {
    match arg(args, name) {
        Some(v) => v,
        None => {
            eprintln!("intermagnet_xyzf: {name} fehlt");
            std::process::exit(2);
        }
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn number(value: &JsonVal) -> Option<f64> {
    match value {
        JsonVal::Num(n) => Some(*n),
        _ => None,
    }
}

fn text(value: &JsonVal) -> Option<&str> {
    match value {
        JsonVal::Str(s) => Some(s),
        _ => None,
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        println!(
            "usage: intermagnet_xyzf_compiler --input <hapi.json> --out <record.json>\n\
             \x20 --dataset <id> --station <code> --name <station name>\n\
             \x20 --lat <deg> --lon <deg> --height <m>\n\
             \x20 --vector-name <observedProperty> --magnitude-name <observedProperty>\n\
             \x20 --url <hapi request url> --retrieved <YYYY-MM-DD>\n\
             \x20 --license <SPDX> --terms <deep url> --cadence <ISO-8601> --frame <text>\n\
             \n\
             One HAPI xyzf delivery becomes one product record with two series:\n\
             the vector (X, Y, Z) and the magnitude (F), copied, in nT."
        );
        return;
    }

    let input = required(&args, "--input");
    let out = required(&args, "--out");
    let dataset = required(&args, "--dataset");
    let station = required(&args, "--station");
    let name = required(&args, "--name");
    let lat = required(&args, "--lat");
    let lon = required(&args, "--lon");
    let height = required(&args, "--height");
    let vector_name = required(&args, "--vector-name");
    let magnitude_name = required(&args, "--magnitude-name");
    let url = required(&args, "--url");
    let retrieved = required(&args, "--retrieved");
    let license = required(&args, "--license");
    let terms = required(&args, "--terms");
    let cadence = required(&args, "--cadence");
    let frame = required(&args, "--frame");

    let raw = match fs::read(&input) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("intermagnet_xyzf: {input} liest nicht: {e}");
            std::process::exit(2);
        }
    };
    let checksum = format!("sha256:{}", sha256_hex(&raw));
    let body = String::from_utf8_lossy(&raw).to_string();
    let Some(root) = parse_json(&body) else {
        eprintln!("intermagnet_xyzf: {input} ist kein JSON");
        std::process::exit(2);
    };
    let JsonVal::Obj(map) = root else {
        eprintln!("intermagnet_xyzf: Wurzel ist kein Objekt");
        std::process::exit(2);
    };
    let Some(JsonVal::Arr(rows)) = map.get("data") else {
        eprintln!("intermagnet_xyzf: data fehlt");
        std::process::exit(2);
    };
    if rows.is_empty() {
        eprintln!("intermagnet_xyzf: data ist leer");
        std::process::exit(2);
    }

    let mut start = String::new();
    let mut end = String::new();
    let mut vector_samples = Vec::new();
    let mut magnitude_samples = Vec::new();

    for row in rows {
        let JsonVal::Arr(cells) = row else {
            continue;
        };
        let Some(time) = cells.first().and_then(text) else {
            continue;
        };
        let Some(JsonVal::Arr(vector)) = cells.get(1) else {
            continue;
        };
        if vector.len() < 3 {
            continue;
        }
        let (Some(x), Some(y), Some(z)) = (
            vector.first().and_then(number),
            vector.get(1).and_then(number),
            vector.get(2).and_then(number),
        ) else {
            continue;
        };
        let Some(f) = cells.get(2).and_then(number) else {
            continue;
        };
        if start.is_empty() {
            start = time.to_string();
        }
        end = time.to_string();
        vector_samples.push(format!(
            "{{\"t\": \"{}\", \"value\": [{x}, {y}, {z}]}}",
            escape(time)
        ));
        magnitude_samples.push(format!(
            "{{\"t\": \"{}\", \"value\": {f}}}",
            escape(time)
        ));
    }

    if start.is_empty() {
        eprintln!("intermagnet_xyzf: keine vollstaendige Zeile in data");
        std::process::exit(2);
    }

    let series = format!(
        "  {{\n   \"observedProperty\": {{\"key\": \"{vn}\", \"name\": \"{vn}\"}},\n   \"procedure\": \"INTERMAGNET fluxgate magnetometer, best-avail\",\n   \"unit\": \"nT\",\n   \"phenomenonTime\": {{\"start\": \"{start}\", \"end\": \"{end}\"}},\n   \"temporalResolution\": \"{cadence}\",\n   \"samples\": [{vector}],\n   \"resultStatus\": \"measured\",\n   \"method\": \"copied\",\n   \"transforms\": []\n  }},\n  {{\n   \"observedProperty\": {{\"key\": \"{mn}\", \"name\": \"{mn}\"}},\n   \"procedure\": \"INTERMAGNET fluxgate magnetometer, best-avail\",\n   \"unit\": \"nT\",\n   \"phenomenonTime\": {{\"start\": \"{start}\", \"end\": \"{end}\"}},\n   \"temporalResolution\": \"{cadence}\",\n   \"samples\": [{magnitude}],\n   \"resultStatus\": \"measured\",\n   \"method\": \"copied\",\n   \"transforms\": []\n  }}",
        vn = escape(&vector_name),
        mn = escape(&magnitude_name),
        start = escape(&start),
        end = escape(&end),
        cadence = escape(&cadence),
        vector = vector_samples.join(", "),
        magnitude = magnitude_samples.join(", ")
    );

    let record = format!(
        "{{\n \"id\": \"measurements:{dataset}\",\n \"title\": \"{title}\",\n \"featureOfInterest\": {{\"type\": \"station\", \"code\": \"{station}\", \"name\": \"{name}\"}},\n \"location\": {{\"wkt\": \"POINT({lon} {lat})\", \"crs\": \"EPSG:4326\", \"height_m\": {height}}},\n \"frame\": \"{frame}\",\n \"center\": \"{station}\",\n \"timeScale\": \"UTC\",\n \"resultTime\": \"{retrieved}\",\n \"series\": [\n{series}\n ],\n \"provenance\": {{\n  \"accessURL\": \"{url}\",\n  \"checksum\": \"{checksum}\",\n  \"publisher\": \"BGS / INTERMAGNET\",\n  \"mediaType\": \"application/json\",\n  \"retrievedAt\": \"{retrieved}\"\n }},\n \"license\": {{\"id\": \"{license}\", \"url\": \"{terms}\"}}\n}}\n",
        dataset = escape(&dataset),
        title = escape(&format!("{name} ({station}), geomagnetic field vector")),
        station = escape(&station),
        name = escape(&name),
        lon = escape(&lon),
        lat = escape(&lat),
        height = escape(&height),
        frame = escape(&frame),
        retrieved = escape(&retrieved),
        series = series,
        url = escape(&url),
        checksum = checksum,
        license = escape(&license),
        terms = escape(&terms)
    );

    if let Err(e) = fs::write(&out, record) {
        eprintln!("intermagnet_xyzf: {out} schreibt nicht: {e}");
        std::process::exit(2);
    }
    println!(
        "intermagnet_xyzf: {} Zeilen, 2 Reihen, {out}",
        vector_samples.len()
    );
}
