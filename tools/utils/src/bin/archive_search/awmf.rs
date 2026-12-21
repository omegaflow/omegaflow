use crate::json;
use crate::net::{anubis_challenge, anubis_solve, urlencode};
use std::process::Command;

const ENDPOINT: &str = "https://register.awmf.org/api/v1/search";
const PUBLIC_API_KEY: &str = "MkI5Y1VIOEJ0ZGhoelNBVXRNM1E6WVFld0pBUF9RLVdJa012UHVPTmRQUQ==";
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

struct Session {
    jar: String,
}

impl Session {
    fn new() -> Self {
        let jar = std::env::temp_dir()
            .join(format!("omegaflow-awmf-{}.jar", std::process::id()))
            .to_string_lossy()
            .to_string();
        Session { jar }
    }

    fn curl(&self, url: &str, api_key: &str, follow: bool) -> Option<(i32, String)> {
        let mut cmd = Command::new("curl");
        let api_header = format!("Api-Key: {api_key}");
        cmd.args([
            "-4",
            "-sS",
            "--max-time",
            "35",
            "-A",
            UA,
            "-H",
            "Accept: application/json",
            "-H",
            "Accept-Language: en-US,en;q=0.9",
            "-H",
            api_header.as_str(),
            "-H",
            "Origin: https://register.awmf.org",
            "-H",
            "Referer: https://register.awmf.org/de/suche",
            "-c",
            self.jar.as_str(),
            "-b",
            self.jar.as_str(),
        ]);
        if follow {
            cmd.arg("-L");
        }
        cmd.args(["-o", "-", "-w", "\n%{http_code}"]);
        cmd.arg(url);
        let out = cmd.output().ok()?;
        let stdout = out.stdout;
        let idx = stdout.iter().rposition(|&b| b == b'\n')?;
        let status = String::from_utf8_lossy(&stdout[idx + 1..])
            .trim()
            .parse::<i32>()
            .ok()?;
        let body = String::from_utf8_lossy(&stdout[..idx]).to_string();
        Some((status, body))
    }

    fn origin_and_path(url: &str) -> Option<(String, String)> {
        let scheme_end = url.find("://")? + 3;
        let path_at = url[scheme_end..].find('/').map(|i| scheme_end + i)?;
        Some((url[..path_at].to_string(), url[path_at..].to_string()))
    }

    fn get_json(&self, url: &str, api_key: &str) -> Result<json::Json, String> {
        let (mut status, mut body) = self
            .curl(url, api_key, false)
            .ok_or_else(|| "no answer from register.awmf.org".to_string())?;
        if body.contains("anubis_challenge") {
            let Some((id, data, diff)) = anubis_challenge(&body) else {
                return Err("Anubis challenge carries no data".to_string());
            };
            let Some((nonce, hash)) = anubis_solve(&data, diff) else {
                return Err("Anubis challenge could not be solved".to_string());
            };
            let (origin, path) = Session::origin_and_path(url)
                .ok_or_else(|| "AWMF endpoint carries no origin".to_string())?;
            let pass = format!(
                "{}/.within.website/x/cmd/anubis/api/pass-challenge?id={}&response={}&nonce={}&redir={}&elapsedTime=500",
                origin,
                urlencode(&id),
                hash,
                nonce,
                urlencode(&path)
            );
            let (pass_status, pass_body) = self
                .curl(&pass, api_key, true)
                .ok_or_else(|| "Anubis pass-challenge gave no answer".to_string())?;
            if pass_status != 200 {
                return Err(format!("Anubis pass-challenge HTTP {pass_status}"));
            }
            let _ = pass_body;
            let retry = self
                .curl(url, api_key, false)
                .ok_or_else(|| "AWMF retry after Anubis gave no answer".to_string())?;
            status = retry.0;
            body = retry.1;
        }
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let Some(v) = json::parse(&body) else {
            let hint = if body.contains("suspicious") {
                "BotStopper refused the request"
            } else if body.contains("anubis") {
                "Anubis challenge did not clear"
            } else {
                "response carries no JSON"
            };
            return Err(hint.to_string());
        };
        let error = v
            .get("meta")
            .and_then(|m| m.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("");
        if v.get("meta")
            .and_then(|m| m.get("status"))
            .and_then(|s| s.as_str())
            == Some("error")
        {
            return Err(format!("refused: {error}"));
        }
        Ok(v)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.jar);
    }
}

pub fn awmf_lines(query: &str, max: usize) -> Vec<String> {
    let session = Session::new();
    let mut offset = 0usize;
    let mut total: Option<u64> = None;
    let (mut lines, stop) = crate::paged::follow_pages(crate::paged::DEFAULT_PAGE_BUDGET, |_| {
        let url = format!(
            "{}?keywords={}&lang=de&limit={}&offset={}",
            ENDPOINT,
            urlencode(query),
            max,
            offset
        );
        match session.get_json(&url, PUBLIC_API_KEY) {
            Ok(v) => {
                let hits = v
                    .get("meta")
                    .and_then(|m| m.get("hits"))
                    .and_then(|h| h.as_scalar_string())
                    .and_then(|h| h.parse::<u64>().ok());
                let out = parse_awmf(&v);
                if total.is_none() {
                    total = hits;
                }
                let count = out.len();
                offset += count;
                let has_more = count >= max && total.is_some_and(|t| (offset as u64) < t);
                (out, has_more)
            }
            Err(reason) => (vec![format!("pending — awmf: {reason}")], false),
        }
    });
    if lines.is_empty() {
        vec![format!("absent — awmf carries no entry: {}", query)]
    } else {
        lines.push(format!("end: {}", stop.label()));
        lines
    }
}

fn field(v: &json::Json, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|f| f.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_awmf(v: &json::Json) -> Vec<String> {
    let mut out = Vec::new();
    let Some(records) = v.get("records").and_then(|r| r.as_arr()) else {
        return out;
    };
    for record in records {
        let Some(url) = field(record, "AWMFDetailPage") else {
            continue;
        };
        let mut line = format!("url {}", url);
        if let Some(name) = field(record, "name") {
            line.push_str(&format!("\ttitle: {}", name));
        }
        if let Some(class) = field(record, "AWMFGuidelineClass") {
            line.push_str(&format!("\tclass: {}", class));
        }
        if let Some(release) = field(record, "AWMFReleaseType") {
            line.push_str(&format!("\trelease: {}", release));
        }
        if let Some(description) = field(record, "description") {
            line.push_str(&format!("\tdescription: {}", description));
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_guideline_fields() {
        let body = r#"{"meta":{"hits":212,"status":"success"},"records":[{"AWMFDetailPage":"https://register.awmf.org/de/leitlinien/detail/nvl-002","AWMFGuidelineClass":"S3","AWMFReleaseType":"Revision","name":"National Asthma Guideline","description":"A measured asthma guideline description."}]}"#;
        let v = json::parse(body).expect("the fixture parses");
        assert_eq!(
            parse_awmf(&v),
            vec!["url https://register.awmf.org/de/leitlinien/detail/nvl-002\ttitle: National Asthma Guideline\tclass: S3\trelease: Revision\tdescription: A measured asthma guideline description.".to_string()]
        );
    }

    #[test]
    fn an_error_body_carries_no_record() {
        let body = r#"{"meta":{"message":"Unauthorized or no request auth token provided","status":"error"}}"#;
        let v = json::parse(body).expect("the fixture parses");
        assert!(parse_awmf(&v).is_empty());
    }

    #[test]
    fn a_record_without_a_detail_page_is_skipped() {
        let body = r#"{"records":[{"name":"No page"}]}"#;
        let v = json::parse(body).expect("the fixture parses");
        assert!(parse_awmf(&v).is_empty());
    }
}
