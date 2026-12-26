use crate::json::{jstr, parse_json};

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

#[cfg(unix)]
fn call(socket: &str, request: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(socket).map_err(|e| format!("connect {socket}: {e}"))?;
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("write {socket}: {e}"))?;
    stream
        .write_all(b"\n")
        .map_err(|e| format!("write {socket}: {e}"))?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|e| format!("read {socket}: {e}"))?;
    Ok(response)
}

#[cfg(not(unix))]
fn call(_socket: &str, _request: &str) -> Result<String, String> {
    Err("the register write gate socket is unavailable on this platform".to_string())
}

pub fn write(path: &str, content: &str) -> Result<String, String> {
    let socket = match std::env::var("OMEGAFLOW_GATE_SOCKET") {
        Ok(value) => value,
        Err(_) => "/run/omegaflow-gate/gate.sock".to_string(),
    };
    let proposal_request = format!(
        "{{\"op\":\"propose\",\"path\":{},\"content\":{}}}",
        quote(path),
        quote(content)
    );
    let proposal_text = call(&socket, &proposal_request)?;
    let proposal = parse_json(proposal_text.trim())
        .ok_or_else(|| format!("gate returned non-JSON proposal response: {proposal_text}"))?;
    if jstr(&proposal, "ok").as_deref() != Some("true") {
        return Err(format!(
            "gate refused {}: {}: {}",
            path,
            match jstr(&proposal, "rule") {
                Some(rule) => rule,
                None => "refused".to_string(),
            },
            match jstr(&proposal, "detail") {
                Some(detail) => detail,
                None => "no detail".to_string(),
            }
        ));
    }
    let token =
        jstr(&proposal, "token").ok_or_else(|| "gate proposal carries no token".to_string())?;
    let commit_request = format!("{{\"op\":\"commit\",\"token\":{}}}", quote(&token));
    let commit_text = call(&socket, &commit_request)?;
    let commit = parse_json(commit_text.trim())
        .ok_or_else(|| format!("gate returned non-JSON commit response: {commit_text}"))?;
    if jstr(&commit, "ok").as_deref() != Some("true") {
        return Err(format!(
            "gate refused commit for {}: {}: {}",
            path,
            match jstr(&commit, "rule") {
                Some(rule) => rule,
                None => "refused".to_string(),
            },
            match jstr(&commit, "detail") {
                Some(detail) => detail,
                None => "no detail".to_string(),
            }
        ));
    }
    Ok(match jstr(&commit, "path") {
        Some(value) => value,
        None => path.to_string(),
    })
}
