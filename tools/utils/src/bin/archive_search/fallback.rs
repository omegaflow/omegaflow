const BLOCKED: &[&str] = &["brave", "exa", "tavily", "serper", "linkup", "youcom"];
const MCP_FIRST: &[&str] = &["brave", "exa", "tavily", "serper", "linkup", "youcom"];

fn block_status(mode: &str, lines: &[String]) -> Option<String> {
    if !BLOCKED.contains(&mode) {
        return None;
    }
    let first = lines.first()?;
    let body = first
        .split_once("] ")
        .map(|(_, body)| body)
        .unwrap_or(first);
    if !body.starts_with("pending") {
        return None;
    }
    for status in ["400", "401", "402", "403", "429", "432"] {
        if body.contains(&format!("HTTP {status}")) {
            return Some(status.to_string());
        }
    }
    None
}

fn relabel(mode: &str, lines: Vec<String>, label: &str) -> Vec<String> {
    lines
        .into_iter()
        .map(|line| {
            if line.starts_with("url ") {
                format!("[{mode}] {line}\t{label}")
            } else {
                format!("[{mode}] {line}")
            }
        })
        .collect()
}

fn mcp_fallback(mode: &str, query: &str, status: &str, max: usize) -> Option<Vec<String>> {
    let providers: [(&str, fn(&str, usize) -> Vec<String>); 3] = [
        ("Exa MCP", crate::mcp::examcp_lines),
        ("You.com MCP", crate::mcp::youmcp_lines),
        ("Gemini", crate::gemini::gemini_lines),
    ];
    for (provider, fetch) in providers {
        let lines = fetch(query, max);
        if lines.iter().any(|line| line.starts_with("url ")) {
            let label = format!("via: {provider} ({mode} {status})");
            return Some(relabel(mode, lines, &label));
        }
    }
    None
}

pub fn apply(mode: &str, query: &str, lines: Vec<String>, max: usize) -> Vec<String> {
    let Some(status) = block_status(mode, &lines) else {
        return lines;
    };
    if MCP_FIRST.contains(&mode) {
        if let Some(out) = mcp_fallback(mode, query, &status, max) {
            return out;
        }
    }
    let alt = crate::four_get_lines(query, max);
    if !alt.iter().any(|l| l.starts_with("url ")) {
        return lines;
    }
    let label = format!("via: 4get ({mode} {status})");
    relabel(mode, alt, &label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_a_blocked_status() {
        let lines = vec!["pending — brave HTTP 402 (billing)".to_string()];
        assert_eq!(block_status("brave", &lines), Some("402".to_string()));
        let witnessed = vec!["[brave] pending — Brave HTTP 402".to_string()];
        assert_eq!(block_status("brave", &witnessed), Some("402".to_string()));
    }

    #[test]
    fn ignores_a_working_arm() {
        let lines = vec!["url https://x\ttitle: x".to_string()];
        assert_eq!(block_status("brave", &lines), None);
    }

    #[test]
    fn ignores_a_mode_outside_the_map() {
        let lines = vec!["pending — openalex HTTP 429".to_string()];
        assert_eq!(block_status("openalex", &lines), None);
    }

    #[test]
    fn recognises_quota_and_auth_statuses_on_remaining_keyed_modes() {
        assert_eq!(
            block_status("brave", &["pending — brave HTTP 401: quota".to_string()]),
            Some("401".to_string())
        );
        assert_eq!(
            block_status(
                "serper",
                &["[serper] pending — Serper HTTP 429".to_string()]
            ),
            Some("429".to_string())
        );
        assert!(MCP_FIRST.contains(&"brave"));
        assert!(MCP_FIRST.contains(&"tavily"));
        assert!(MCP_FIRST.contains(&"youcom"));
    }
}
