use crate::json::{self, Json};
use crate::net::{json_escape, post, urlencode};

const KEY_NAME: &str = "GEMINI_API_KEY";
const MODEL: &str = "gemini-flash-lite-latest";
const ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/models";

fn api_url(model: &str, key: &str) -> String {
    format!(
        "{}/{}:generateContent?key={}",
        ENDPOINT,
        urlencode(model),
        urlencode(key)
    )
}

fn extract_text(v: &Json) -> String {
    let mut parts = Vec::new();
    if let Some(items) = v
        .get("candidates")
        .and_then(|c| c.as_arr())
        .and_then(|c| c.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_arr())
    {
        for part in items {
            if let Some(text) = part.get("text").and_then(|t| t.as_str()) {
                let text = text.trim();
                if !text.is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
    }
    parts.join("\n")
}

fn error_message(body: &str) -> String {
    if let Some(v) = json::parse(body) {
        if let Some(message) = v
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
        {
            return message
                .split_whitespace()
                .take(24)
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
    body.chars().take(180).collect()
}

fn answer_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| format!("answer: {}", line))
        .collect()
}

fn grounding_lines(v: &Json, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let Some(chunks) = v
        .get("candidates")
        .and_then(|c| c.as_arr())
        .and_then(|c| c.first())
        .and_then(|c| c.get("groundingMetadata"))
        .and_then(|g| g.get("groundingChunks"))
        .and_then(|c| c.as_arr())
    else {
        return out;
    };
    for chunk in chunks {
        let Some(web) = chunk.get("web") else {
            continue;
        };
        let Some(uri) = web
            .get("uri")
            .and_then(|u| u.as_str())
            .filter(|u| !u.is_empty())
        else {
            continue;
        };
        let title = web.get("title").and_then(|t| t.as_str()).unwrap_or("");
        let mut line = format!("url {}", uri);
        if !title.is_empty() {
            line.push_str(&format!("\ttitle: {}", title));
        }
        line.push_str("\tvia: Gemini Google Search");
        out.push(line);
        if out.len() >= max {
            break;
        }
    }
    out
}

fn native_grounded_lines(query: &str, key: &str, max: usize) -> Result<Vec<String>, String> {
    let body = format!(
        "{{\"contents\":[{{\"parts\":[{{\"text\":\"{}\"}}]}}],\"tools\":[{{\"google_search\":{{}}}}]}}",
        json_escape(query)
    );
    match post(&api_url(MODEL, key), &body, &[], "45") {
        Some(f) if f.status == Some(200) => {
            let Some(v) = json::parse(&f.body) else {
                return Err("Gemini response carries no JSON".to_string());
            };
            let mut out = answer_lines(&extract_text(&v));
            let sources = grounding_lines(&v, max);
            if sources.is_empty() {
                return Err("Gemini Google Search returned no sources".to_string());
            }
            out.extend(sources);
            Ok(out)
        }
        Some(f) => Err(format!(
            "HTTP {}: {}",
            f.status_text(),
            error_message(&f.body)
        )),
        None => Err("no network".to_string()),
    }
}

fn parse_search_line(line: &str) -> Option<(String, String, String)> {
    let mut url = String::new();
    let mut title = String::new();
    let mut description = String::new();
    for segment in line.split('\t') {
        if let Some(rest) = segment.strip_prefix("url ") {
            url = rest.trim().to_string();
        } else if let Some(rest) = segment.strip_prefix("title: ") {
            title = rest.trim().to_string();
        } else if let Some(rest) = segment.strip_prefix("description: ") {
            description = rest.trim().to_string();
        } else if let Some(rest) = segment.strip_prefix("content: ") {
            description = rest.trim().to_string();
        }
    }
    if url.is_empty() {
        return None;
    }
    Some((url, title, description))
}

fn search_context(query: &str, max: usize) -> Vec<String> {
    let n = max.clamp(1, 6);
    let mut lines = crate::mcp::youmcp_lines(query, n);
    if !lines.iter().any(|l| l.starts_with("url ")) {
        lines = crate::four_get_lines(query, n);
    }
    lines
        .into_iter()
        .filter(|line| line.starts_with("url "))
        .filter(|line| parse_search_line(line).is_some())
        .collect()
}

fn context_prompt(query: &str, context: &[String]) -> String {
    let mut prompt = String::from(
        "Answer the user's query concisely in the same language. Use ONLY the web results below as evidence; if they are insufficient, say so. Cite each used result with its number like [1].\n\nQuery: ",
    );
    prompt.push_str(query);
    prompt.push_str("\n\nWeb results:\n");
    for (i, line) in context.iter().enumerate() {
        if let Some((url, title, description)) = parse_search_line(line) {
            let desc: String = description.chars().take(500).collect();
            prompt.push_str(&format!(
                "[{}] {}\nURL: {}\n{}\n\n",
                i + 1,
                title,
                url,
                desc
            ));
        }
    }
    prompt
}

fn synthesize_lines(
    query: &str,
    key: &str,
    context: &[String],
    max: usize,
) -> Result<Vec<String>, String> {
    let prompt = context_prompt(query, context);
    let body = format!(
        "{{\"contents\":[{{\"parts\":[{{\"text\":\"{}\"}}]}}],\"generationConfig\":{{\"temperature\":0.2,\"maxOutputTokens\":900}}}}",
        json_escape(&prompt)
    );
    match post(&api_url(MODEL, key), &body, &[], "45") {
        Some(f) if f.status == Some(200) => {
            let Some(v) = json::parse(&f.body) else {
                return Err("Gemini response carries no JSON".to_string());
            };
            let text = extract_text(&v);
            if text.trim().is_empty() {
                return Err("Gemini returned no answer text".to_string());
            }
            let mut out = answer_lines(&text);
            for line in context.iter().take(max) {
                if let Some((url, title, description)) = parse_search_line(line) {
                    let mut source = format!("url {}", url);
                    if !title.is_empty() {
                        source.push_str(&format!("\ttitle: {}", title));
                    }
                    if !description.is_empty() {
                        let d: String = description.chars().take(220).collect();
                        source.push_str(&format!("\tdescription: {}", d));
                    }
                    source.push_str("\tvia: Gemini + web results");
                    out.push(source);
                }
            }
            Ok(out)
        }
        Some(f) => Err(format!(
            "HTTP {}: {}",
            f.status_text(),
            error_message(&f.body)
        )),
        None => Err("no network".to_string()),
    }
}

pub fn gemini_lines(query: &str, max: usize) -> Vec<String> {
    let Some(key) = crate::token::secret(KEY_NAME).filter(|k| !k.trim().is_empty()) else {
        return vec![format!(
            "pending — {KEY_NAME} absent from .secrets.local/.env"
        )];
    };
    let native_error = match native_grounded_lines(query, &key, max) {
        Ok(lines) => return lines,
        Err(reason) => reason,
    };
    let context = search_context(query, max);
    if context.is_empty() {
        return vec![format!(
            "pending — gemini: {native_error}; no web results for context synthesis"
        )];
    }
    match synthesize_lines(query, &key, &context, max) {
        Ok(lines) => lines,
        Err(reason) => vec![format!(
            "pending — gemini: {native_error}; synthesis {reason}"
        )],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_text_and_grounding_sources() {
        let body = r#"{"candidates":[{"content":{"parts":[{"text":"Hello\nWorld"}]},"groundingMetadata":{"groundingChunks":[{"web":{"uri":"https://example.org/a","title":"A"}}]}}]}"#;
        let v = json::parse(body).unwrap();
        assert_eq!(extract_text(&v), "Hello\nWorld");
        assert_eq!(
            grounding_lines(&v, 5),
            vec!["url https://example.org/a\ttitle: A\tvia: Gemini Google Search".to_string()]
        );
    }

    #[test]
    fn parses_mcp_result_lines_as_context_and_cites_them() {
        let line = "url https://example.org/a\ttitle: A\tdescription: Some snippet";
        let (url, title, desc) = parse_search_line(line).unwrap();
        assert_eq!(url, "https://example.org/a");
        assert_eq!(title, "A");
        assert_eq!(desc, "Some snippet");
        let prompt = context_prompt("frage", &[line.to_string()]);
        assert!(prompt.contains("[1] A"));
        assert!(prompt.contains("URL: https://example.org/a"));
        assert!(prompt.contains("Query: frage"));
    }

    #[test]
    fn api_url_escapes_key_and_model() {
        let url = api_url("gemini-flash-lite-latest", "a+b/c");
        assert!(
            url.contains("/gemini-flash-lite-latest:generateContent?"),
            "{url}"
        );
        assert!(url.contains("key=a%2Bb%2Fc"), "{url}");
    }
}
