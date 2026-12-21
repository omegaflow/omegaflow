use crate::net::{get, urlencode};
use crate::secrets::resolve_secret;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const SSDC_ORIGIN: &str = "https://tools.ssdc.asi.it";

fn attr_value(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn hidden_value(body: &str, name: &str) -> Option<String> {
    let mut rest = body;
    while let Some(i) = rest.find("<input") {
        let after = &rest[i..];
        let end = after.find('>')?;
        let tag = &after[..end];
        if attr_value(tag, "name").as_deref() == Some(name) {
            return attr_value(tag, "value");
        }
        rest = &after[end..];
    }
    None
}

fn ticket_present(headers: &str) -> bool {
    headers.contains("ticket=ST-")
}

fn page_marker(body: &str) -> &'static str {
    if body.contains("ticket=ST-") || body.contains("CURRENTCASUSER") {
        "authenticated (js redirect)"
    } else if body.contains("name=\"execution\"") || body.contains("name=\"lt\"") {
        "login form still present"
    } else if body.to_ascii_lowercase().contains("logout") || body.contains("退出") {
        "authenticated (logout marker)"
    } else {
        "no login form"
    }
}

const PAGE_MARKERS: &[&str] = &["logout", "登录", "验证", "error", "账号"];

fn marker_report(body: &str) -> String {
    let lower = body.to_ascii_lowercase();
    PAGE_MARKERS
        .iter()
        .map(|marker| {
            format!(
                "{marker}={}",
                if lower.contains(&marker.to_ascii_lowercase()) {
                    "yes"
                } else {
                    "no"
                }
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn page_title(body: &str) -> Option<String> {
    let start = body.find("<title")?;
    let open_end = body[start..].find('>')? + start + 1;
    let end = body[open_end..].find("</title>")? + open_end;
    let title = body[open_end..end].trim();
    if title.is_empty() {
        None
    } else {
        Some(title.chars().take(160).collect())
    }
}

fn header_statuses(headers: &str) -> Vec<String> {
    headers
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            if !parts.next()?.starts_with("HTTP/") {
                return None;
            }
            parts.next().map(str::to_string)
        })
        .collect()
}

fn header_values(headers: &str, name: &str) -> Vec<String> {
    headers
        .lines()
        .filter_map(|line| {
            let (key, value) = line.trim().split_once(':')?;
            if key.eq_ignore_ascii_case(name) {
                Some(value.trim().to_string())
            } else {
                None
            }
        })
        .collect()
}

fn redact_credentials(url: &str) -> String {
    let mut out = url.to_string();
    for key in ["ticket", "jsessionid"] {
        let needle = format!("{key}=");
        let mut search = 0;
        while let Some(pos) = out[search..].find(&needle) {
            let start = search + pos + needle.len();
            let end = match out[start..].find(|c| c == '&' || c == '#' || c == ' ' || c == '"') {
                Some(i) => start + i,
                None => out.len(),
            };
            out.replace_range(start..end, "<redacted>");
            search = start + "<redacted>".len();
        }
    }
    out
}

fn ssdc_form(user: &str, pass: &str, lt: &str) -> String {
    format!(
        "username={}&password={}&lt={}&warn=true",
        urlencode(user),
        urlencode(pass),
        urlencode(lt)
    )
}

fn temp_file(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("archive_search-{tag}-{}-{n}", std::process::id()))
}

fn session_args(jar: &Path, headers: &Path) -> Vec<String> {
    let jar = jar.to_string_lossy().to_string();
    let headers = headers.to_string_lossy().to_string();
    vec![
        "--cookie-jar".to_string(),
        jar.clone(),
        "--cookie".to_string(),
        jar,
        "--dump-header".to_string(),
        headers,
    ]
}

fn fetch(url: &str, extra: &[String]) -> Option<crate::net::Fetch> {
    let refs: Vec<&str> = extra.iter().map(String::as_str).collect();
    get(url, &refs, "40")
}

fn cleanup(paths: &[&Path]) {
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
}

fn push_login_report(
    lines: &mut Vec<String>,
    headers: &Path,
    post_url: &str,
    f: &crate::net::Fetch,
) {
    lines.push(format!("login POST HTTP {}", f.status_text()));
    let header_text = match std::fs::read_to_string(headers) {
        Ok(text) => text,
        Err(_) => String::new(),
    };
    if let Some(status) = header_statuses(&header_text).first() {
        lines.push(format!("post status {status}"));
    }
    let locations = header_values(&header_text, "Location");
    match locations.first() {
        Some(location) => lines.push(format!("post location {}", redact_credentials(location))),
        None => lines.push("post location absent".to_string()),
    }
    let final_url = match locations.last() {
        Some(url) => url.as_str(),
        None => post_url,
    };
    lines.push(format!("final url {}", redact_credentials(final_url)));
    let ticket = ticket_present(&header_text) || ticket_present(&f.body);
    lines.push(format!(
        "ticket {}",
        if ticket { "present" } else { "absent" }
    ));
    lines.push(format!("page {}", page_marker(&f.body)));
    lines.push(format!("page markers {}", marker_report(&f.body)));
    if let Some(title) = page_title(&f.body) {
        lines.push(format!("page title {title}"));
    }
}

pub fn ssdc_auth_lines(service: &str, env: &HashMap<String, String>) -> Vec<String> {
    let service = service.trim();
    if service.is_empty() {
        return vec!["usage — archive_search --ssdc-auth <service-url>".to_string()];
    }
    let user = resolve_secret("{SSDC_USER}", env);
    if user.is_empty() {
        return vec!["pending — SSDC_USER unresolved".to_string()];
    }
    let pass = resolve_secret("{SSDC_PASS}", env);
    if pass.is_empty() {
        return vec!["pending — SSDC_PASS unresolved".to_string()];
    }
    let login = format!("{SSDC_ORIGIN}/cas/login?service={}", urlencode(service));
    let jar = temp_file("ssdc-jar");
    let headers = temp_file("ssdc-headers");
    let common = session_args(&jar, &headers);
    let mut lines = vec!["ssdc-auth — CAS login".to_string()];
    let Some(page) = fetch(&login, &common) else {
        cleanup(&[&jar, &headers]);
        return vec!["pending — no network".to_string()];
    };
    lines.push(format!("login GET HTTP {}", page.status_text()));
    let Some(lt) = hidden_value(&page.body, "lt") else {
        lines.push("pending — the login form carries no lt".to_string());
        cleanup(&[&jar, &headers]);
        return lines;
    };
    let mut extra = common.clone();
    extra.push("-X".to_string());
    extra.push("POST".to_string());
    extra.push("-H".to_string());
    extra.push("Content-Type: application/x-www-form-urlencoded".to_string());
    extra.push("--data".to_string());
    extra.push(ssdc_form(&user, &pass, &lt));
    match fetch(&login, &extra) {
        Some(f) => push_login_report(&mut lines, &headers, &login, &f),
        None => lines.push("pending — no network".to_string()),
    }
    cleanup(&[&jar, &headers]);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_fields_are_read_from_the_form() {
        let body = "<form action=\"login;jsessionid=AB12?service=x\">\
<input type=\"hidden\" name=\"lt\" value=\"LT-42-abc\" />\
<input name=\"execution\" value=\"e1s1\" type=\"hidden\"/></form>";
        assert_eq!(hidden_value(body, "lt"), Some("LT-42-abc".to_string()));
        assert_eq!(hidden_value(body, "execution"), Some("e1s1".to_string()));
        assert_eq!(hidden_value(body, "miss"), None);
    }

    #[test]
    fn ssdc_form_carries_the_cas_fields() {
        let form = ssdc_form("bob", "pw", "LT-9");
        assert_eq!(form, "username=bob&password=pw&lt=LT-9&warn=true");
    }

    #[test]
    fn ticket_is_read_from_the_location_header() {
        let headers = "HTTP/1.1 302 Found\r\nLocation: https://tools.ssdc.asi.it/app?ticket=ST-1234-xyz\r\n\r\n";
        assert!(ticket_present(headers));
        assert!(!ticket_present("HTTP/1.1 200 OK\r\n\r\n"));
    }

    #[test]
    fn the_js_redirect_body_carries_the_ticket() {
        let body = "href = 'https://www.nssdc.ac.cn:443/logindo?CURRENTCASUSER=x&ticket=ST-4329-abc-cas01.example.org';\nwindow.location = href;";
        assert!(ticket_present(body));
        assert_eq!(page_marker(body), "authenticated (js redirect)");
    }

    #[test]
    fn a_missing_secret_flows_as_pending_without_network() {
        let empty = HashMap::new();
        assert_eq!(
            ssdc_auth_lines("https://x/s", &empty),
            vec!["pending — SSDC_USER unresolved".to_string()]
        );
        assert_eq!(
            ssdc_auth_lines("", &empty),
            vec!["usage — archive_search --ssdc-auth <service-url>".to_string()]
        );
    }

    #[test]
    fn the_page_marker_names_what_is_visible() {
        assert_eq!(
            page_marker("<input name=\"execution\" value=\"e\">"),
            "login form still present"
        );
        assert_eq!(
            page_marker("<a href=\"/logout\">Logout</a>"),
            "authenticated (logout marker)"
        );
        assert_eq!(page_marker("<p>welcome</p>"), "no login form");
    }

    #[test]
    fn headers_reveal_status_and_redacted_location() {
        let headers = "HTTP/1.1 302 Found\r\nLocation: https://www.nssdc.ac.cn/logindo?ticket=ST-99-abcdef\r\n\r\nHTTP/1.1 200 OK\r\n\r\n";
        assert_eq!(
            header_statuses(headers),
            vec!["302".to_string(), "200".to_string()]
        );
        let locations = header_values(headers, "Location");
        assert_eq!(
            redact_credentials(&locations[0]),
            "https://www.nssdc.ac.cn/logindo?ticket=<redacted>"
        );
    }

    #[test]
    fn redaction_leaves_a_clean_url_untouched() {
        assert_eq!(
            redact_credentials("https://tools.ssdc.asi.it/"),
            "https://tools.ssdc.asi.it/"
        );
    }

    #[test]
    fn marker_report_names_the_present_strings() {
        let report = marker_report("<html>验证码 <a href=\"/logout\">Logout</a></html>");
        assert!(report.contains("logout=yes"));
        assert!(report.contains("验证=yes"));
        assert!(report.contains("error=no"));
    }

    #[test]
    fn title_is_read_from_the_page() {
        assert_eq!(
            page_title("<html><title>统一身份认证</title></html>"),
            Some("统一身份认证".to_string())
        );
        assert_eq!(page_title("<html></html>"), None);
    }
}
