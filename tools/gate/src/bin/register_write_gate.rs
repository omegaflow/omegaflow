use std::collections::HashMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::gate::register_write::{
    RegisterPolicy, RegisterProposal, RegisterValidator, RegisterWriteGate, WriteGateRefusal,
};
use omegaflow::json::{JsonVal, jstr, parse_json};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn ok(fields: &str) -> String {
    if fields.is_empty() {
        "{\"ok\":true}\n".to_string()
    } else {
        format!("{{\"ok\":true,{fields}}}\n")
    }
}

fn fail(rule: &str, detail: &str) -> String {
    format!(
        "{{\"ok\":false,\"rule\":{},\"detail\":{}}}\n",
        quote(rule),
        quote(detail)
    )
}

fn rejected(r: &WriteGateRefusal) -> String {
    fail(r.rule, &r.detail)
}

fn field(value: &JsonVal, key: &str) -> Result<String, String> {
    jstr(value, key).ok_or_else(|| format!("request carries no {key} string"))
}

struct Validator {
    work_root: String,
    release_root: String,
}

impl Validator {
    fn temp_path(&self, tag: &str, name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "omegaflow-gate-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::create_dir_all(&dir);
        dir.join(name)
    }
}

impl RegisterValidator for Validator {
    fn check(&self, path: &str, _current: &str, proposed: &str) -> Result<(), Vec<String>> {
        let mut reasons: Vec<String> = Vec::new();
        if proposed.trim().is_empty() {
            reasons.push("the proposed register content is empty".to_string());
        }
        if proposed.contains('\0') {
            reasons.push("the proposed register content carries NUL".to_string());
        }
        if !proposed.ends_with('\n') {
            reasons.push("the proposed register content loses its final newline".to_string());
        }
        if !reasons.is_empty() {
            return Err(reasons);
        }
        let name = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("register");
        let tmp = self.temp_path("check", name);
        if let Err(e) = fs::write(&tmp, proposed) {
            return Err(vec![format!("cannot stage {path} for validation: {e}")]);
        }
        let mut commands: Vec<(&str, Vec<String>)> = Vec::new();
        if path.ends_with(".tsv") {
            commands.push((
                "register_invariants",
                vec![
                    format!("{}/bin/register_invariants", self.work_root),
                    tmp.to_string_lossy().into_owned(),
                ],
            ));
        }
        let check_token = name.trim_end_matches(".tsv").trim_end_matches(".φ");
        let skip_schema =
            path.ends_with(".φ") && matches!(check_token, "measurements" | "delivery");
        if !skip_schema {
            commands.push((
                "schema_check",
                vec![
                    format!("{}/bin/schema_check", self.work_root),
                    tmp.to_string_lossy().into_owned(),
                ],
            ));
        }
        for (label, args) in commands {
            let mut cmd = Command::new("/usr/bin/node");
            cmd.args(&args);
            cmd.current_dir(if path.ends_with(".φ") {
                &self.release_root
            } else {
                &self.work_root
            });
            if label == "schema_check" {
                cmd.current_dir(&self.work_root);
            }
            match cmd.output() {
                Ok(out) if out.status.success() => {}
                Ok(out) => {
                    let text = format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    );
                    let first: Vec<&str> = text
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .take(4)
                        .collect();
                    reasons.push(format!("{label}: {}", first.join(" | ")));
                }
                Err(e) => reasons.push(format!("{label}: cannot execute: {e}")),
            }
        }
        let _ = fs::remove_file(&tmp);
        if let Some(dir) = tmp.parent() {
            let _ = fs::remove_dir(dir);
        }
        if reasons.is_empty() {
            Ok(())
        } else {
            Err(reasons)
        }
    }
}

fn gate_for(
    scope_path: &str,
    work_root: &str,
    release_root: &str,
) -> Result<(RegisterWriteGate<Validator>, RegisterWriteGate<Validator>), String> {
    let scope = fs::read_to_string(scope_path).map_err(|e| format!("read {scope_path}: {e}"))?;
    let mut work_paths = Vec::new();
    let mut release_paths = Vec::new();
    for line in scope.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.ends_with(".φ") {
            release_paths.push(trimmed.to_string());
        } else {
            work_paths.push(trimmed.to_string());
        }
    }
    let work_gate = RegisterWriteGate::new(
        RegisterPolicy::from_paths(work_paths),
        work_root,
        Validator {
            work_root: work_root.to_string(),
            release_root: release_root.to_string(),
        },
    );
    let release_gate = RegisterWriteGate::new(
        RegisterPolicy::from_paths(release_paths),
        release_root,
        Validator {
            work_root: work_root.to_string(),
            release_root: release_root.to_string(),
        },
    );
    Ok((work_gate, release_gate))
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let socket = match arg(&args, "--socket") {
        Some(v) => v,
        None => {
            eprintln!("register_write_gate: --socket fehlt");
            std::process::exit(2);
        }
    };
    let journal = match arg(&args, "--journal") {
        Some(v) => v,
        None => {
            eprintln!("register_write_gate: --journal fehlt");
            std::process::exit(2);
        }
    };
    let work_root = match arg(&args, "--work-root") {
        Some(v) => v,
        None => {
            eprintln!("register_write_gate: --work-root fehlt");
            std::process::exit(2);
        }
    };
    let release_root = match arg(&args, "--release-root") {
        Some(v) => v,
        None => {
            eprintln!("register_write_gate: --release-root fehlt");
            std::process::exit(2);
        }
    };
    let scope = match arg(&args, "--scope") {
        Some(v) => v,
        None => {
            eprintln!("register_write_gate: --scope fehlt");
            std::process::exit(2);
        }
    };
    let (work_gate, release_gate) = match gate_for(&scope, &work_root, &release_root) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("register_write_gate: {e}");
            std::process::exit(1);
        }
    };
    if let Some(parent) = PathBuf::from(&socket).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if PathBuf::from(&socket).exists() {
        let _ = fs::remove_file(&socket);
    }
    let listener = match UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("register_write_gate: bind {socket}: {e}");
            std::process::exit(1);
        }
    };
    let mut proposals: HashMap<String, RegisterProposal> = HashMap::new();
    let mut seq = 0u64;
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                eprintln!("register_write_gate: accept: {e}");
                continue;
            }
        };
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let Some(value) = parse_json(line.trim()) else {
            let mut out = &stream;
            let _ = out.write_all(fail("gate-json", "request is not JSON").as_bytes());
            continue;
        };
        let op = match field(&value, "op") {
            Ok(v) => v,
            Err(e) => {
                let mut out = &stream;
                let _ = out.write_all(fail("gate-field", &e).as_bytes());
                continue;
            }
        };
        let response = match op.as_str() {
            "health" => ok("\"service\":\"omegaflow-gate\""),
            "propose" => {
                let (path, content) = match (field(&value, "path"), field(&value, "content")) {
                    (Ok(path), Ok(content)) => (path, content),
                    (Err(e), _) | (_, Err(e)) => {
                        let mut out = &stream;
                        let _ = out.write_all(fail("gate-field", &e).as_bytes());
                        continue;
                    }
                };
                let gate = if path.ends_with(".φ") {
                    &release_gate
                } else {
                    &work_gate
                };
                match gate.propose(&path, &content) {
                    Ok(proposal) => {
                        seq += 1;
                        let token = format!(
                            "p{}-{}",
                            SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map_or(0, |d| d.as_secs()),
                            seq
                        );
                        let path_out = proposal.path().to_string();
                        proposals.insert(token.clone(), proposal);
                        format!(
                            "{{\"ok\":true,\"token\":{},\"path\":{}}}\n",
                            quote(&token),
                            quote(&path_out)
                        )
                    }
                    Err(r) => rejected(&r),
                }
            }
            "commit" => {
                let token = match field(&value, "token") {
                    Ok(v) => v,
                    Err(e) => {
                        let mut out = &stream;
                        let _ = out.write_all(fail("gate-field", &e).as_bytes());
                        continue;
                    }
                };
                match proposals.remove(&token) {
                    Some(proposal) => {
                        let path = proposal.path().to_string();
                        let before = match fs::read(
                            PathBuf::from(if path.ends_with(".φ") {
                                &release_root
                            } else {
                                &work_root
                            })
                            .join(&path),
                        ) {
                            Ok(b) => sha256_hex(&b),
                            Err(_) => "absent".to_string(),
                        };
                        let gate = if path.ends_with(".φ") {
                            &release_gate
                        } else {
                            &work_gate
                        };
                        match gate.commit(proposal) {
                            Ok(receipt) => {
                                let after = match fs::read(
                                    PathBuf::from(if receipt.path.ends_with(".φ") {
                                        &release_root
                                    } else {
                                        &work_root
                                    })
                                    .join(&receipt.path),
                                ) {
                                    Ok(b) => sha256_hex(&b),
                                    Err(_) => "absent".to_string(),
                                };
                                let ts = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .map_or(0, |d| d.as_secs());
                                let journal_line = format!(
                                    "{ts}\t{}\t{}\t{before}\t{after}\n",
                                    receipt.path, receipt.bytes
                                );
                                if let Some(parent) = PathBuf::from(&journal).parent() {
                                    let _ = fs::create_dir_all(parent);
                                }
                                let _ = OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(&journal)
                                    .and_then(|mut f| f.write_all(journal_line.as_bytes()));
                                format!(
                                    "{{\"ok\":true,\"path\":{},\"bytes\":{}}}\n",
                                    quote(&receipt.path),
                                    receipt.bytes
                                )
                            }
                            Err(r) => rejected(&r),
                        }
                    }
                    None => fail("gate-token", "unknown or already committed proposal token"),
                }
            }
            _ => fail("gate-op", "unknown op; use health, propose or commit"),
        };
        let mut out = &stream;
        let _ = out.write_all(response.as_bytes());
    }
}
