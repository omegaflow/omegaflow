use crate::json::{self, Json};
use crate::net::{get, json_escape, post, urlencode};

const TIMEOUT_JINA: &str = "35";
const TIMEOUT_FC: &str = "35";
const TIMEOUT_EXA: &str = "30";
const TIMEOUT_TAVILY: &str = "30";
const TIMEOUT_LINKUP: &str = "25";
const TIMEOUT_CF: &str = "25";
const TIMEOUT_RAW: &str = "30";

fn text_keys(v: &Json) -> Option<String> {
    match v {
        Json::Str(s) => {
            if s.trim().is_empty() {
                None
            } else {
                Some(s.clone())
            }
        }
        Json::Arr(items) => items.iter().find_map(text_keys),
        Json::Obj(map) => {
            for key in [
                "markdown",
                "content",
                "text",
                "raw_content",
                "rawContent",
                "body",
                "html",
            ] {
                if let Some(v) = map.get(key) {
                    if let Some(text) = text_keys(v) {
                        return Some(text);
                    }
                }
            }
            for key in ["data", "result", "results", "output", "response"] {
                if let Some(v) = map.get(key) {
                    if let Some(text) = text_keys(v) {
                        return Some(text);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn json_fail(body: &str, status: &str) -> String {
    let detail = json::parse(body).and_then(|v| {
        if let Some(err) = v.get("error") {
            if let Some(message) = err.get("message").and_then(|m| m.as_str()) {
                return Some(message.to_string());
            }
            if let Some(message) = err.as_str() {
                return Some(message.to_string());
            }
        }
        v.get("message")
            .and_then(|m| m.as_str())
            .map(str::to_string)
    });
    match detail {
        Some(message) if !message.trim().is_empty() => format!("HTTP {status}: {message}"),
        _ => format!("HTTP {status}"),
    }
}

fn jina(url: &str) -> Result<String, String> {
    let reader = crate::jina::reader_url(url);
    let headers = [
        "-H",
        "Accept: text/markdown, text/plain, */*",
        "-H",
        "X-Timeout: 30",
    ];
    match get(&reader, &headers, TIMEOUT_JINA) {
        Some(f) if f.status == Some(200) => {
            if f.body.trim().is_empty() {
                Err("HTTP 200 with empty body".to_string())
            } else {
                Ok(f.body)
            }
        }
        Some(f) => Err(format!("HTTP {}", f.status_text())),
        None => Err("no network".to_string()),
    }
}

fn firecrawl(url: &str) -> Result<String, String> {
    let token = match crate::token::secret("FIRECRAWL_API_KEY") {
        Some(token) => token,
        None => String::new(),
    };
    let body = format!(
        "{{\"url\":\"{}\",\"formats\":[\"markdown\"],\"onlyMainContent\":false}}",
        json_escape(url)
    );
    let auth = format!("Authorization: Bearer {}", token);
    let headers: Vec<&str> = if token.trim().is_empty() {
        vec!["Accept: application/json"]
    } else {
        vec![auth.as_str(), "Accept: application/json"]
    };
    let mut fetched = post(
        "https://api.firecrawl.dev/v2/scrape",
        &body,
        &headers,
        TIMEOUT_FC,
    );
    if let Some(f) = &fetched {
        if !token.trim().is_empty()
            && matches!(
                f.status,
                Some(401) | Some(402) | Some(403) | Some(429) | Some(432)
            )
        {
            fetched = post(
                "https://api.firecrawl.dev/v2/scrape",
                &body,
                &["Accept: application/json"],
                TIMEOUT_FC,
            );
        }
    }
    match fetched {
        Some(f) if f.status == Some(200) => {
            if let Some(text) = json::parse(&f.body).as_ref().and_then(text_keys) {
                Ok(text)
            } else {
                Err(json_fail(&f.body, "200"))
            }
        }
        Some(f) => Err(json_fail(&f.body, &f.status_text())),
        None => Err("no network".to_string()),
    }
}

fn exa(url: &str) -> Result<String, String> {
    let token = crate::token::secret("EXA_API_KEY")
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| "EXA_API_KEY absent".to_string())?;
    let body = format!(
        "{{\"urls\":[\"{}\"],\"text\":true,\"livecrawl\":\"always\"}}",
        json_escape(url)
    );
    let auth = format!("x-api-key: {}", token);
    let headers = [auth.as_str(), "Accept: application/json"];
    match post("https://api.exa.ai/contents", &body, &headers, TIMEOUT_EXA) {
        Some(f) if f.status == Some(200) => {
            let v = json::parse(&f.body).ok_or_else(|| "response carries no JSON".to_string())?;
            if let Some(text) = text_keys(&v) {
                return Ok(text);
            }
            let reason = v
                .get("statuses")
                .and_then(|s| s.as_arr())
                .and_then(|s| s.first())
                .and_then(|s| s.get("error"))
                .and_then(|e| e.get("tag"))
                .and_then(|t| t.as_str());
            Err(match reason {
                Some(tag) => format!("no content ({tag})"),
                None => "no content".to_string(),
            })
        }
        Some(f) => Err(json_fail(&f.body, &f.status_text())),
        None => Err("no network".to_string()),
    }
}

fn tavily(url: &str) -> Result<String, String> {
    let token = crate::token::secret("TAVILY_API_KEY")
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| "TAVILY_API_KEY absent".to_string())?;
    let body = format!("{{\"urls\":[\"{}\"]}}", json_escape(url));
    let auth = format!("Authorization: Bearer {}", token);
    let headers = [auth.as_str(), "Accept: application/json"];
    match post(
        "https://api.tavily.com/extract",
        &body,
        &headers,
        TIMEOUT_TAVILY,
    ) {
        Some(f) if f.status == Some(200) => {
            let v = json::parse(&f.body).ok_or_else(|| "response carries no JSON".to_string())?;
            if let Some(text) = text_keys(&v) {
                return Ok(text);
            }
            let failed = v
                .get("failed_results")
                .and_then(|f| f.as_arr())
                .and_then(|f| f.first())
                .and_then(|f| f.get("error"))
                .and_then(|e| e.as_str());
            Err(match failed {
                Some(message) => format!("failed: {message}"),
                None => "no content".to_string(),
            })
        }
        Some(f) => Err(json_fail(&f.body, &f.status_text())),
        None => Err("no network".to_string()),
    }
}

fn linkup(url: &str) -> Result<String, String> {
    let token = crate::token::secret("LINKUP_API_KEY")
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| "LINKUP_API_KEY absent".to_string())?;
    let body = format!("{{\"url\":\"{}\"}}", json_escape(url));
    let auth = format!("Authorization: Bearer {}", token);
    let headers = [auth.as_str(), "Accept: application/json"];
    match post(
        "https://api.linkup.so/v1/fetch",
        &body,
        &headers,
        TIMEOUT_LINKUP,
    ) {
        Some(f) if f.status == Some(200) => json::parse(&f.body)
            .as_ref()
            .and_then(text_keys)
            .ok_or_else(|| json_fail(&f.body, "200")),
        Some(f) => Err(json_fail(&f.body, &f.status_text())),
        None => Err("no network".to_string()),
    }
}

fn cloudflare(url: &str) -> Result<String, String> {
    let account = crate::token::secret("CLOUDFLARE_ACCOUNT_ID")
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| "CLOUDFLARE_ACCOUNT_ID absent".to_string())?;
    let token = crate::token::secret("CLOUDFLARE_API_TOKEN")
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            crate::token::secret("CLOUDFLARE_WORKERS_TOKEN").filter(|v| !v.trim().is_empty())
        });
    let email = crate::token::secret("CLOUDFLARE_EMAIL").filter(|v| !v.trim().is_empty());
    let key = crate::token::secret("CLOUDFLARE_API_KEY").filter(|v| !v.trim().is_empty());
    let mut auth_headers: Vec<String> = Vec::new();
    if let Some(token) = &token {
        auth_headers.push(format!("Authorization: Bearer {token}"));
    } else if let (Some(email), Some(key)) = (email, key) {
        auth_headers.push(format!("X-Auth-Email: {email}"));
        auth_headers.push(format!("X-Auth-Key: {key}"));
    } else {
        return Err("CLOUDFLARE_API_TOKEN/CLOUDFLARE_API_KEY absent".to_string());
    }
    let endpoint = format!(
        "https://api.cloudflare.com/client/v4/accounts/{}/browser-rendering/markdown",
        urlencode(&account)
    );
    let body = format!(
        "{{\"url\":\"{}\",\"gotoOptions\":{{\"timeout\":30000,\"waitUntil\":\"domcontentloaded\"}}}}",
        json_escape(url)
    );
    let refs: Vec<&str> = auth_headers.iter().map(String::as_str).collect();
    match post(&endpoint, &body, &refs, TIMEOUT_CF) {
        Some(f) if f.status == Some(200) => json::parse(&f.body)
            .as_ref()
            .and_then(text_keys)
            .ok_or_else(|| "response carries no markdown".to_string()),
        Some(f) => Err(json_fail(&f.body, &f.status_text())),
        None => Err("no network".to_string()),
    }
}

fn raw_fetch(url: &str, out: Option<&str>) -> Result<Vec<String>, String> {
    let headers = [
        "-H",
        "User-Agent: Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/126 Safari/537.36",
        "-H",
        "Accept: */*",
    ];
    match get(url, &headers, TIMEOUT_RAW) {
        Some(f) if f.status == Some(200) => {
            let binary = f.raw.iter().any(|&b| b == 0) || std::str::from_utf8(&f.raw).is_err();
            if binary {
                if let Some(path) = out {
                    let Some(parent) = std::path::Path::new(path).parent() else {
                        return Err(format!("output path carries no parent: {path}"));
                    };
                    if !parent.as_os_str().is_empty() && !parent.exists() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    std::fs::write(path, &f.raw)
                        .map_err(|e| format!("cannot write {path}: {e}"))?;
                    return Ok(vec![format!(
                        "file {}\tbytes: {}\tvia: direct/proton",
                        path,
                        f.raw.len()
                    )]);
                }
                return Err(format!(
                    "binary response ({} bytes); pass --out <file> to save it",
                    f.raw.len()
                ));
            }
            let text = String::from_utf8_lossy(&f.raw).to_string();
            if text.trim().is_empty() {
                Err("empty body".to_string())
            } else {
                Ok(text.lines().map(str::to_string).collect())
            }
        }
        Some(f) => Err(format!("HTTP {}", f.status_text())),
        None => Err("no network".to_string()),
    }
}

pub fn fetch_lines(input: &str, out: Option<&str>) -> Vec<String> {
    let url = input.trim();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return vec![format!(
            "usage — archive_search --fetch <http(s)-url> [--out <file-for-binary>] (got: {input})"
        )];
    }
    crate::token::set_secrets(crate::load_env_map());
    let providers: [(&str, fn(&str) -> Result<String, String>); 6] = [
        ("jina", jina),
        ("firecrawl", firecrawl),
        ("exa", exa),
        ("tavily", tavily),
        ("linkup", linkup),
        ("cloudflare", cloudflare),
    ];
    let mut errors: Vec<String> = Vec::new();
    for (name, run) in providers {
        match run(url) {
            Ok(text) => {
                eprintln!("fetch: {name}");
                return text.lines().map(str::to_string).collect();
            }
            Err(reason) => errors.push(format!("{name}: {reason}")),
        }
    }
    match raw_fetch(url, out) {
        Ok(lines) => {
            eprintln!("fetch: direct/proton");
            lines
        }
        Err(reason) => {
            errors.push(format!("direct/proton: {reason}"));
            vec![format!("pending — fetch failed: {}", errors.join("; "))]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_markdown_from_nested_provider_shapes() {
        let firecrawl =
            json::parse("{\"success\":true,\"data\":{\"markdown\":\"# Title\\nBody\"}}").unwrap();
        assert_eq!(text_keys(&firecrawl).as_deref(), Some("# Title\nBody"));
        let exa = json::parse(r#"{"results":[{"url":"https://x","text":"Exa text"}]}"#).unwrap();
        assert_eq!(text_keys(&exa).as_deref(), Some("Exa text"));
        let cloudflare = json::parse("{\"success\":true,\"result\":\"# CF\"}").unwrap();
        assert_eq!(text_keys(&cloudflare).as_deref(), Some("# CF"));
    }

    #[test]
    fn rejects_non_http_input() {
        let lines = fetch_lines("file:///etc/passwd", None);
        assert!(lines[0].starts_with("usage — archive_search --fetch"));
    }
}
