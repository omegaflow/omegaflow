use omegaflow::json::{JsonVal, parse_json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::Command;

const EMBEDDED_LICENCES: &str = include_str!("../../../../src/archivar/licences.tsv");

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn load_licences(path: Option<&str>) -> Result<HashMap<String, String>, String> {
    let text = match path {
        Some(p) => std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?,
        None => EMBEDDED_LICENCES.to_string(),
    };
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let (Some(term), Some(verdict)) = (parts.next(), parts.next()) else {
            continue;
        };
        map.insert(
            term.trim().to_ascii_lowercase(),
            verdict.trim().to_ascii_lowercase(),
        );
    }
    Ok(map)
}

fn register_urls() -> HashMap<String, String> {
    let mut known = HashMap::new();
    for path in [
        "phi/sources.tsv",
        "phi/measurements.\u{03c6}",
        "phi/ephemerides.tsv",
        "phi/ephemerides.\u{03c6}",
    ] {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let mut title = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                title.clear();
                continue;
            }
            if let Some(rest) = line.strip_prefix("title ") {
                title = rest.trim().to_string();
            }
            for key in ["accessURL ", "url ", "distribution "] {
                if let Some(rest) = line.strip_prefix(key) {
                    let url = rest.split_whitespace().next().unwrap_or("").to_string();
                    if !url.is_empty() {
                        known.insert(url, title.clone());
                    }
                }
            }
        }
    }
    known
}

fn field<'a>(root: &'a JsonVal, key: &str) -> Option<&'a JsonVal> {
    match root {
        JsonVal::Obj(map) => map.get(key),
        _ => None,
    }
}

fn text_of(v: Option<&JsonVal>) -> Option<String> {
    match v {
        Some(JsonVal::Str(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(JsonVal::Num(n)) => Some(format!("{n}")),
        _ => None,
    }
}

fn licence_token(fields: &JsonVal) -> Option<String> {
    let keys = ["license", "licence", "licence_token", "terms"];
    for key in keys {
        if let Some(v) = field(fields, key).and_then(|v| text_of(Some(v))) {
            return Some(
                v.split_whitespace()
                    .next()
                    .unwrap_or(&v)
                    .to_ascii_lowercase(),
            );
        }
    }
    None
}

fn escape_tsv(s: &str) -> String {
    s.replace('\t', " ").replace(['\n', '\r'], " ")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "usage: discovery_harvest [--in <jsonl>] [--out <tsv>] [--licences <tsv>]\n\
             \x20      [--archive-search <bin> -- <arm args...>]\n\
             Input JSONL comes from `archive_search --<arm> ... --jsonl`."
        );
        return;
    }

    let input_path = arg_value(&args, "--in");
    let out_path = arg_value(&args, "--out");
    let licence_path = arg_value(&args, "--licences");
    let archive_bin = arg_value(&args, "--archive-search");
    let arm_args: Vec<String> = match args.iter().position(|a| a == "--") {
        Some(i) => args[i + 1..].to_vec(),
        None => Vec::new(),
    };
    if archive_bin.is_some() && arm_args.is_empty() {
        eprintln!("discovery_harvest: --archive-search needs arm arguments after --");
        std::process::exit(2);
    }
    let licences = match load_licences(licence_path.as_deref()) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("discovery_harvest: {e}");
            std::process::exit(2);
        }
    };
    let known = register_urls();

    let mut input = String::new();
    if let Some(bin) = archive_bin {
        let mut cmd = Command::new(&bin);
        cmd.args(&arm_args).arg("--jsonl");
        let output = match cmd.output() {
            Ok(o) => o,
            Err(e) => {
                eprintln!("discovery_harvest: run {bin}: {e}");
                std::process::exit(2);
            }
        };
        if output.status.code() == Some(3) {
            eprintln!("discovery_harvest: arm returned no hit (exit 3)");
        } else if !output.status.success() {
            eprintln!(
                "discovery_harvest: {bin} exited {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            );
            std::process::exit(2);
        }
        input = String::from_utf8_lossy(&output.stdout).into_owned();
    } else if let Some(path) = input_path {
        input = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("discovery_harvest: read {path}: {e}");
                std::process::exit(2);
            }
        };
    } else {
        if let Err(e) = std::io::stdin().read_to_string(&mut input) {
            eprintln!("discovery_harvest: stdin: {e}");
            std::process::exit(2);
        }
    }

    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (lineno, line) in input.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(root) = parse_json(line) else {
            eprintln!("discovery_harvest: line {}: not JSON — skipped", lineno + 1);
            continue;
        };
        let mode = text_of(field(&root, "mode"));
        let Some(url) = text_of(field(&root, "url")) else {
            continue;
        };
        if !seen.insert(url.clone()) {
            continue;
        }
        if known.contains_key(&url) {
            continue;
        }
        let empty = JsonVal::Obj(HashMap::new());
        let fields = field(&root, "fields").unwrap_or(&empty);
        let title = match text_of(field(fields, "title")) {
            Some(value) => value,
            None => "absent".to_string(),
        };
        let token = licence_token(fields);
        let verdict = match token.as_deref().and_then(|t| licences.get(t).cloned()) {
            Some(value) => value,
            None => {
                if token.is_some() {
                    "unknown".to_string()
                } else {
                    "no-licence".to_string()
                }
            }
        };
        let status = match verdict.as_str() {
            "admitted" => "pending",
            "declined" => "declined",
            _ => "pending",
        };
        let via = match field(&root, "via") {
            Some(JsonVal::Arr(v)) => v
                .iter()
                .filter_map(|x| text_of(Some(x)))
                .collect::<Vec<_>>()
                .join(","),
            _ => String::new(),
        };
        let mode_text = match mode {
            Some(value) => escape_tsv(&value),
            None => "absent".to_string(),
        };
        rows.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            mode_text,
            escape_tsv(&url),
            escape_tsv(&title),
            escape_tsv(token.as_deref().unwrap_or("absent")),
            verdict,
            status,
            escape_tsv(&via)
        ));
    }

    let mut body = String::from("mode\turl\ttitle\tlicense\tverdict\tstatus\tvia\n");
    for row in &rows {
        body.push_str(row);
        body.push('\n');
    }
    let written = match out_path {
        Some(path) => {
            if let Some(parent) = std::path::Path::new(&path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(&path, &body) {
                Ok(()) => {
                    eprintln!(
                        "discovery_harvest: {} candidate row(s) → {path}",
                        rows.len()
                    );
                    true
                }
                Err(e) => {
                    eprintln!("discovery_harvest: write {path}: {e}");
                    false
                }
            }
        }
        None => {
            let mut stdout = std::io::stdout();
            stdout.write_all(body.as_bytes()).is_ok()
        }
    };
    if !written {
        std::process::exit(1);
    }
}
