use super::*;

pub(crate) fn append_ca(cmd: &mut Command) {
    let path = match std::env::var("OMEGAFLOW_CA_BUNDLE") {
        Ok(p) if !p.is_empty() && std::path::Path::new(&p).is_file() => p,
        _ => return,
    };
    cmd.arg("--cacert").arg(path);
}

pub const FETCH_BUDGET: usize = 1 << 3;

pub const FETCH_VOID_CAP: u32 = 1 << 2;

pub const FETCH_DURATION_RING: usize = 1 << 4;

pub const CONNECT_BOUND_S: u64 = 1 << 5;

pub const TRANSFER_BOUND_S: u64 = 1 << 11;

pub const FILE_RESUME_ATTEMPTS: u64 = 1 << 2;

pub const RESUME_DELAY_S: u64 = 2;

#[derive(Clone, Copy)]
pub enum RetryPolicy {
    Transient,
    All,
}

fn append_retry(cmd: &mut Command, retry: RetryPolicy, attempts: u64, retry_max_time_s: u64) {
    cmd.arg("--retry")
        .arg(attempts.to_string())
        .arg("--retry-delay")
        .arg("2")
        .arg("--retry-max-time")
        .arg(retry_max_time_s.to_string());
    match retry {
        RetryPolicy::Transient => {
            cmd.arg("--retry-connrefused");
        }
        RetryPolicy::All => {
            cmd.arg("--retry-all-errors");
        }
    }
}

fn github_curl_text(url: &str, token: &str) -> Option<String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-s")
        .arg("-S")
        .arg("-f")
        .arg("-L")
        .arg("-m")
        .arg("32")
        .arg("-H")
        .arg("Accept: application/vnd.github+json")
        .arg("-H")
        .arg(format!("Authorization: Bearer {token}"))
        .arg("-H")
        .arg("User-Agent: omegaflow");
    append_ca(&mut cmd);
    cmd.arg(url);
    let output = cmd.output().ok()?;
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        None
    }
}

pub(crate) fn github_asset_url(url: &str, token: &str) -> Option<String> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.splitn(5, '/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next()? != "releases" || parts.next()? != "download" {
        return None;
    }
    let tail = parts.next()?;
    let (tag, name) = tail.split_once('/')?;
    let name = name.split('?').next()?;
    let api = format!("https://api.github.com/repos/{owner}/{repo}/releases/tags/{tag}");
    let text = github_curl_text(&api, token)?;
    let value = super::json::parse_json(&text)?;
    let super::json::JsonVal::Obj(root) = value else {
        return None;
    };
    let super::json::JsonVal::Arr(assets) = root.get("assets")? else {
        return None;
    };
    for asset in assets {
        let super::json::JsonVal::Obj(fields) = asset else {
            continue;
        };
        let Some(super::json::JsonVal::Str(asset_name)) = fields.get("name") else {
            continue;
        };
        if asset_name != name {
            continue;
        }
        let Some(super::json::JsonVal::Num(id)) = fields.get("id") else {
            return None;
        };
        return Some(format!(
            "https://api.github.com/repos/{owner}/{repo}/releases/assets/{}",
            *id as u64
        ));
    }
    None
}

pub(crate) fn resolved_url(url: &str) -> String {
    if let Ok(token) = std::env::var("GH_TOKEN")
        && let Some(asset) = github_asset_url(url, &token)
    {
        return asset;
    }
    url.to_string()
}

pub fn fetch_raw_with(
    url: &str,
    body: Option<&str>,
    headers: &[(String, String)],
    retry: RetryPolicy,
    transfer_bound_s: u64,
) -> Option<String> {
    if url.starts_with("s3://") {
        if body.is_some() {
            return None;
        }
        return super::range::fetch_s3_whole(url).map(|b| String::from_utf8_lossy(&b).into_owned());
    }
    let target = resolved_url(url);
    let through_api = target != url;
    let connect_t = CONNECT_BOUND_S;
    let mut cmd = Command::new("curl");
    cmd.arg("-s").arg("-S").arg("-f").arg("-L").arg("-g");
    append_retry(&mut cmd, retry, 3, transfer_bound_s);
    cmd.arg("-m")
        .arg(transfer_bound_s.to_string())
        .arg("--connect-timeout")
        .arg(connect_t.to_string())
        .arg("--speed-limit")
        .arg("1")
        .arg("--speed-time")
        .arg("128");
    if let Some(b) = body {
        cmd.arg("-X").arg("POST");
        cmd.arg("-d").arg(b);
    }
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{}: {}", k, v));
    }
    if through_api {
        cmd.arg("-H").arg("Accept: application/octet-stream");
    }
    if let Ok(token) = std::env::var("GH_TOKEN")
        && !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        && through_api
    {
        cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
    }
    append_ca(&mut cmd);
    cmd.arg(&target);
    let output = cmd.output().ok()?;
    if output.status.success() {
        if output.stdout.starts_with(&[0x1f, 0x8b])
            && let Some(text) = gunzip(&output.stdout)
        {
            return Some(String::from_utf8_lossy(&text).into_owned());
        }
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        eprintln!(
            "\r\x1b[Kfetch returned ({}): {} {}",
            output.status,
            redact_secret(url),
            stderr.trim()
        );
        None
    }
}

pub fn fetch_raw(url: &str, body: Option<&str>, headers: &[(String, String)]) -> Option<String> {
    fetch_raw_with(url, body, headers, RetryPolicy::Transient, TRANSFER_BOUND_S)
}

pub fn curl_base(retry: RetryPolicy, transfer_bound_s: u64, parallel_max: u8) -> Command {
    let connect_t = CONNECT_BOUND_S;
    let mut cmd = Command::new("curl");
    cmd.arg("-s").arg("-S").arg("-f").arg("-L").arg("-g");
    append_retry(&mut cmd, retry, 5, transfer_bound_s);
    if parallel_max > 0 {
        cmd.arg("--parallel")
            .arg("--parallel-max")
            .arg(parallel_max.to_string());
    }
    cmd.arg("-m")
        .arg(transfer_bound_s.to_string())
        .arg("--connect-timeout")
        .arg(connect_t.to_string())
        .arg("--speed-limit")
        .arg("1")
        .arg("--speed-time")
        .arg("128");
    append_ca(&mut cmd);
    cmd
}

pub fn fetch_raw_bytes_with(
    url: &str,
    retry: RetryPolicy,
    transfer_bound_s: u64,
) -> Option<Vec<u8>> {
    if url.starts_with("s3://") {
        return super::range::fetch_s3_whole(url);
    }
    let mut cmd = curl_base(retry, transfer_bound_s, 0);
    if let Ok(token) = std::env::var("GH_TOKEN")
        && !token.is_empty()
        && (url.starts_with("https://api.github.com/") || url.starts_with("https://github.com/"))
    {
        cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
    }
    cmd.arg(url);
    let output = cmd.output().ok()?;
    if output.status.success() {
        return Some(output.stdout);
    }
    if url.starts_with("https://github.com/")
        && std::env::var("GH_TOKEN").is_ok()
        && let Some(bytes) = gh_release_download(url)
    {
        return Some(bytes);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    eprintln!(
        "\r\x1b[Kfetch_bytes returned ({}): {} {}",
        output.status,
        redact_secret(url),
        stderr.trim()
    );
    None
}

fn gh_release_download(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("https://github.com/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 6 || parts[2] != "releases" || parts[3] != "download" {
        return None;
    }
    let repo = format!("{}/{}", parts[0], parts[1]);
    let tag = parts[4];
    let name = parts[5..].join("/");
    let tmp = std::env::temp_dir().join(format!(
        "omegaflow-gh-{}-{}",
        std::process::id(),
        name.replace('/', "_")
    ));
    let out = Command::new("gh")
        .arg("release")
        .arg("download")
        .arg(tag)
        .arg("--repo")
        .arg(&repo)
        .arg("--pattern")
        .arg(&name)
        .arg("--output")
        .arg(&tmp)
        .arg("--clobber")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let bytes = std::fs::read(&tmp).ok();
    let _ = std::fs::remove_file(&tmp);
    bytes
}

pub fn fetch_raw_to_file_with(
    url: &str,
    retry: RetryPolicy,
    transfer_bound_s: u64,
    path: &std::path::Path,
) -> Option<u64> {
    let mut attempt = 0u64;
    loop {
        let mut cmd = curl_base(retry, transfer_bound_s, 0);
        if let Ok(token) = std::env::var("GH_TOKEN")
            && !token.is_empty()
        {
            cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
        }
        cmd.arg("-C").arg("-");
        cmd.arg("-o").arg(path);
        cmd.arg(url);
        let output = cmd.output().ok()?;
        if output.status.success() {
            return std::fs::metadata(path).ok().map(|m| m.len());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        eprintln!(
            "\r\x1b[Kfetch_to_file returned ({}): {} {}",
            output.status,
            redact_secret(url),
            stderr.trim()
        );
        attempt += 1;
        if attempt >= FILE_RESUME_ATTEMPTS {
            return None;
        }
        if !std::fs::metadata(path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
        {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_secs(RESUME_DELAY_S));
    }
}

pub fn fetch_raw_bytes(url: &str) -> Option<Vec<u8>> {
    fetch_raw_bytes_with(url, RetryPolicy::Transient, TRANSFER_BOUND_S)
}

pub fn read_bytes_source(spec: &str) -> Result<Vec<u8>, String> {
    if spec.starts_with("http://") || spec.starts_with("https://") {
        fetch_raw_bytes(spec).ok_or_else(|| format!("{spec}: fetch returned void"))
    } else {
        std::fs::read(spec).map_err(|e| format!("read {spec}: {e}"))
    }
}

pub fn read_text_source(spec: &str) -> Result<String, String> {
    read_bytes_source(spec).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub fn read_text_url_or_file(spec: &str) -> Option<String> {
    read_text_source(spec).ok()
}

pub fn register_asset_url(asset: &str) -> Option<String> {
    let filename = asset.rsplit('/').next()?;
    if let Ok(content) = std::fs::read_to_string("phi/sources.tsv") {
        let mut fallback: Option<String> = None;
        for block in content.split("\n\n") {
            let Some(title) = block
                .lines()
                .find_map(|l| l.strip_prefix("title ").map(str::trim))
            else {
                continue;
            };
            if title.is_empty() {
                continue;
            }
            let Some(url) = block
                .lines()
                .find_map(|l| l.strip_prefix("accessURL ").map(|s| s.trim().to_string()))
            else {
                continue;
            };
            if title == asset {
                return Some(url);
            }
            if fallback.is_none() && title.rsplit('/').next() == Some(filename) {
                fallback = Some(url);
            }
        }
        if fallback.is_some() {
            return fallback;
        }
    }
    let eph = std::fs::read_to_string("phi/ephemerides.tsv").ok()?;
    for block in eph.split("\n\n") {
        let Some(dist) = block
            .lines()
            .find_map(|l| l.strip_prefix("distribution ").map(str::trim))
        else {
            continue;
        };
        if dist.ends_with(asset) || dist.rsplit('/').next() == Some(filename) {
            return Some(dist.to_string());
        }
    }
    None
}

pub fn fetch_asset_bytes(asset: &str) -> Option<Vec<u8>> {
    if asset.starts_with("http://") || asset.starts_with("https://") {
        return fetch_raw_bytes(asset);
    }
    let filename = asset.rsplit('/').next()?;
    let cached = content_dir().join(filename);
    if let Ok(bytes) = std::fs::read(&cached)
        && !bytes.is_empty()
    {
        return Some(bytes);
    }
    if let Some(bytes) = compile_asset_locally(asset, &cached) {
        return Some(bytes);
    }
    let url = register_asset_url(asset)?;
    fetch_raw_bytes(&url)
}

fn register_asset_block(asset: &str) -> Option<String> {
    let filename = asset.rsplit('/').next()?;
    let content = std::fs::read_to_string("phi/sources.tsv").ok()?;
    let mut fallback = None;
    for block in content.split("\n\n") {
        let Some(title) = block
            .lines()
            .find_map(|l| l.strip_prefix("title ").map(str::trim))
        else {
            continue;
        };
        if title == asset {
            return Some(block.to_string());
        }
        if fallback.is_none() && title.rsplit('/').next() == Some(filename) {
            fallback = Some(block.to_string());
        }
    }
    fallback
}

fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    for ch in line.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn compile_asset_locally(asset: &str, cache_path: &std::path::Path) -> Option<Vec<u8>> {
    let block = register_asset_block(asset)?;
    let compiler_rel = block
        .lines()
        .find_map(|l| l.strip_prefix("wasGeneratedBy ").map(str::trim))?;
    if compiler_rel.ends_with("raw_mirror.rs") || compiler_rel.ends_with("url_fetch.rs") {
        return None;
    }
    let stem = compiler_rel.rsplit('/').next()?.strip_suffix(".rs")?;
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?.join(stem);
    if !bin.is_file() {
        return None;
    }
    let mut args = match block
        .lines()
        .find_map(|l| l.strip_prefix("harvest ").map(str::trim))
    {
        Some(line) => shell_words(line),
        None => Vec::new(),
    };
    if args
        .first()
        .is_some_and(|a| a.contains("tools/harvest/src/bin/"))
    {
        args.remove(0);
    }
    let out = cache_path.to_string_lossy().into_owned();
    let mut out_set = false;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" {
            if i + 1 < args.len() {
                args[i + 1] = out.clone();
                out_set = true;
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    if !out_set {
        args.push("--out".to_string());
        args.push(out);
    }
    if let Some(parent) = cache_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let status = Command::new(&bin).args(&args).status().ok()?;
    if !status.success() {
        return None;
    }
    let bytes = std::fs::read(cache_path).ok()?;
    if bytes.is_empty() { None } else { Some(bytes) }
}

pub fn fetch_release_or_parts(url: &str) -> Option<Vec<u8>> {
    if let Some(body) = fetch_raw_bytes(url) {
        return Some(body);
    }
    let manifest_text = fetch_raw(&format!("{url}.parts"), None, &[])?;
    let manifest = crate::archivar::cdn::parse_parts_manifest(&manifest_text)?;
    let base = url.rsplit_once('/').map(|(dir, _)| dir)?;
    let mut body = Vec::new();
    for (name, sha, len) in &manifest.parts {
        let part = fetch_raw_bytes(&format!("{base}/{name}"))?;
        if part.len() as u64 != *len || crate::archivar::sha256::sha256_hex(&part) != *sha {
            return None;
        }
        body.extend_from_slice(&part);
    }
    if crate::archivar::sha256::sha256_hex(&body) != manifest.total_sha256 {
        return None;
    }
    Some(body)
}

pub fn fetch_raw_bytes_headers_with(
    url: &str,
    headers: &[(String, String)],
    retry: RetryPolicy,
    transfer_bound_s: u64,
) -> Option<Vec<u8>> {
    if url.starts_with("s3://") {
        return super::range::fetch_s3_whole(url);
    }
    let mut cmd = curl_base(retry, transfer_bound_s, 0);
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{}: {}", k, v));
    }
    cmd.arg(url);
    let output = cmd.output().ok()?;
    if output.status.success() {
        Some(output.stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        eprintln!(
            "\r\x1b[Kfetch_bytes_headers returned ({}): {} {}",
            output.status,
            redact_secret(url),
            stderr.trim()
        );
        None
    }
}

pub fn fetch_raw_bytes_headers(url: &str, headers: &[(String, String)]) -> Option<Vec<u8>> {
    fetch_raw_bytes_headers_with(url, headers, RetryPolicy::Transient, TRANSFER_BOUND_S)
}

fn redirect_target(
    url: &str,
    headers: &[(String, String)],
    retry: RetryPolicy,
    transfer_bound_s: u64,
) -> Option<String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-s").arg("-S").arg("-f").arg("-g");
    append_retry(&mut cmd, retry, 3, transfer_bound_s);
    cmd.arg("-m")
        .arg(transfer_bound_s.to_string())
        .arg("--connect-timeout")
        .arg(CONNECT_BOUND_S.to_string())
        .arg("--speed-limit")
        .arg("1")
        .arg("--speed-time")
        .arg("128")
        .arg("-o")
        .arg("/dev/null")
        .arg("-w")
        .arg("%{redirect_url}");
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{}: {}", k, v));
    }
    append_ca(&mut cmd);
    cmd.arg(url);
    let output = cmd.output().ok()?;
    let target = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if target.is_empty() {
        None
    } else {
        Some(target)
    }
}

pub fn fetch_raw_bytes_headers_redirect_with(
    url: &str,
    headers: &[(String, String)],
    retry: RetryPolicy,
    transfer_bound_s: u64,
) -> Option<Vec<u8>> {
    if url.starts_with("s3://") {
        return super::range::fetch_s3_whole(url);
    }
    match redirect_target(url, headers, retry, transfer_bound_s) {
        Some(target) => fetch_raw_bytes_with(&target, retry, transfer_bound_s),
        None => fetch_raw_bytes_headers_with(url, headers, retry, transfer_bound_s),
    }
}

pub fn fetch_raw_bytes_headers_redirect(
    url: &str,
    headers: &[(String, String)],
) -> Option<Vec<u8>> {
    fetch_raw_bytes_headers_redirect_with(url, headers, RetryPolicy::Transient, TRANSFER_BOUND_S)
}

pub fn fetch_head_status(url: &str, headers: &[(String, String)]) -> Option<u16> {
    let run = |with_range: bool| -> Option<u16> {
        let mut cmd = Command::new("curl");
        cmd.arg("-s")
            .arg("-S")
            .arg("-L")
            .arg("-g")
            .arg("-o")
            .arg("/dev/null")
            .arg("-w")
            .arg("%{http_code}")
            .arg("-m")
            .arg("15")
            .arg("--connect-timeout")
            .arg("5");
        if with_range {
            cmd.arg("-r")
                .arg("0-0")
                .arg("--max-filesize")
                .arg("8388608");
        } else {
            cmd.arg("-I");
        }
        for (k, v) in headers {
            cmd.arg("-H").arg(format!("{}: {}", k, v));
        }
        append_ca(&mut cmd);
        cmd.arg(url);
        let out = cmd.output().ok()?;
        let code = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u16>()
            .ok()?;
        if code > 0 && (out.status.success() || (200..400).contains(&code)) {
            Some(code)
        } else {
            None
        }
    };
    match run(false) {
        Some(code) if (200..400).contains(&code) => Some(code),
        _ => run(true),
    }
}

pub fn fetch_raw_probe(
    url: &str,
    body: Option<&str>,
    headers: &[(String, String)],
) -> Option<String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-s")
        .arg("-S")
        .arg("-f")
        .arg("-L")
        .arg("-g")
        .arg("--retry")
        .arg("1")
        .arg("--retry-all-errors")
        .arg("--retry-delay")
        .arg("1")
        .arg("-m")
        .arg("10")
        .arg("--connect-timeout")
        .arg("5");
    if let Some(b) = body {
        cmd.arg("-X")
            .arg("POST")
            .arg("-H")
            .arg("Content-Type: application/json")
            .arg("-d")
            .arg(b);
    }
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{}: {}", k, v));
    }
    append_ca(&mut cmd);
    cmd.arg(url);
    let output = cmd.output().ok()?;
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        None
    }
}

pub fn fetch_raw_bytes_post_with(
    url: &str,
    body: Option<&str>,
    headers: &[(String, String)],
    retry: RetryPolicy,
    transfer_bound_s: u64,
) -> Option<Vec<u8>> {
    let connect_t = CONNECT_BOUND_S;
    let mut cmd = Command::new("curl");
    cmd.arg("-s").arg("-S").arg("-f").arg("-L");
    append_retry(&mut cmd, retry, 5, transfer_bound_s);
    cmd.arg("-m")
        .arg(transfer_bound_s.to_string())
        .arg("--connect-timeout")
        .arg(connect_t.to_string())
        .arg("--speed-limit")
        .arg("1")
        .arg("--speed-time")
        .arg("128")
        .arg("-X")
        .arg("POST");
    if let Some(b) = body {
        cmd.arg("-H")
            .arg("Content-Type: application/json")
            .arg("-d")
            .arg(b);
    }
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{}: {}", k, v));
    }
    append_ca(&mut cmd);
    cmd.arg(url);
    let output = cmd.output().ok()?;
    if output.status.success() {
        Some(output.stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        eprintln!(
            "fetch_bytes_post returned ({}): {} {}",
            output.status,
            redact_secret(url),
            stderr.trim()
        );
        None
    }
}

pub fn fetch_raw_bytes_post(
    url: &str,
    body: Option<&str>,
    headers: &[(String, String)],
) -> Option<Vec<u8>> {
    fetch_raw_bytes_post_with(url, body, headers, RetryPolicy::Transient, TRANSFER_BOUND_S)
}

pub type Origin = u32;

#[derive(Clone)]
pub struct OriginState {
    pub fetched: f64,
    pub started: f64,
    pub prev_epoch: f64,
    pub prev_abs: [f64; 3],
    pub prev_motion: Option<Motion>,
    pub resid_ema: f64,
    pub has_prev: bool,
    pub failures: u32,
    pub in_flight: bool,
}

pub fn stale_after(fetched: f64, failures: u32, ttl: u64, now: f64) -> bool {
    now - fetched >= (ttl as f64 / Φ) * (2f64).powi(failures.min(FETCH_VOID_CAP) as i32)
}

pub fn origin_stale(
    origins: &HashMap<Origin, OriginState>,
    origin: Origin,
    ttl: u64,
    now: f64,
    jump_epoch: Option<f64>,
) -> bool {
    match origins.get(&origin) {
        Some(o) => {
            let jumped = match jump_epoch {
                Some(j) => o.fetched < j,
                None => false,
            };
            !o.in_flight && (stale_after(o.fetched, o.failures, ttl, now) || jumped)
        }
        None => true,
    }
}

pub fn begin_fetch(origins: &mut HashMap<Origin, OriginState>, origin: Origin, now: f64) {
    let st = origins.entry(origin).or_insert(OriginState {
        fetched: now,
        started: now,
        prev_epoch: now,
        prev_abs: [0.0, 0.0, 0.0],
        prev_motion: None,
        resid_ema: 0.0,
        has_prev: false,
        failures: 0,
        in_flight: false,
    });
    st.started = now;
    st.in_flight = true;
}

pub fn settle_fetch(st: &mut OriginState, ok: bool, now: f64) {
    st.fetched = now;
    st.in_flight = false;
    if ok {
        st.failures = 0;
    } else {
        st.failures = (st.failures + 1).min(FETCH_VOID_CAP);
    }
}

pub fn record_fetch_duration(
    ring: &mut [f64; FETCH_DURATION_RING],
    len: &mut usize,
    idx: &mut usize,
    d: f64,
) {
    ring[*idx] = d;
    *idx = (*idx + 1) % FETCH_DURATION_RING;
    *len = (*len + 1).min(FETCH_DURATION_RING);
}

pub fn load_origin_clock(path: &str) -> HashMap<String, (f64, u32)> {
    let mut clock = HashMap::new();
    let Ok(content) = std::fs::read_to_string(path) else {
        return clock;
    };
    let mut lines = content.lines();
    match lines.next() {
        Some("origin_clock 1") => {}
        _ => return clock,
    }
    for line in lines {
        let mut parts = line.splitn(3, ' ');
        let Some(fetched) = parts.next().and_then(|p| p.parse::<f64>().ok()) else {
            continue;
        };
        let Some(failures) = parts.next().and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        let Some(url) = parts.next() else {
            continue;
        };
        clock.insert(url.to_string(), (fetched, failures));
    }
    clock
}

pub fn save_origin_clock(path: &str, clock: &HashMap<String, (f64, u32)>) {
    let mut out = String::from("origin_clock 1\n");
    for (url, (fetched, failures)) in clock {
        out.push_str(&format!("{fetched} {failures} {url}\n"));
    }
    if std::fs::write(path, out).is_err() {
        eprintln!(
            "origin clock {}: write void — the clock starts absent next run",
            path
        );
    }
}

pub fn median_fetch_duration(ring: &[f64; FETCH_DURATION_RING], len: usize) -> Option<f64> {
    if len == 0 {
        return None;
    }
    let mut vals: Vec<f64> = ring[..len].to_vec();
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = len / 2;
    if len % 2 == 1 {
        Some(vals[mid])
    } else {
        Some((vals[mid - 1] + vals[mid]) / 2.0)
    }
}

pub type PresenceSample = (f64, f64, f64, f64, f64, f64, f64, f64, f64, f64);

pub fn presence_gate(
    presences: &[PresenceSample],
    pos: (f64, f64, f64),
    reach: f64,
    body_radius: f64,
    v_anchor: Option<[f64; 3]>,
    median_fetch: Option<f64>,
) -> bool {
    presences
        .iter()
        .any(|&(_, px, py, pz, _range, vx, vy, vz, _thrust, grid_step)| {
            let limit = reach + body_radius.max(Φ * grid_step);
            let dx = pos.0 - px;
            let dy = pos.1 - py;
            let dz = pos.2 - pz;
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            if dist <= limit {
                return true;
            }
            if vx * vx + vy * vy + vz * vz == 0.0 {
                return false;
            }
            let [ax, ay, az] = match v_anchor {
                Some(a) => a,
                None => return false,
            };
            let median = match median_fetch {
                Some(m) => m,
                None => return false,
            };
            let rel = [vx - ax, vy - ay, vz - az];
            let closing = (rel[0] * dx + rel[1] * dy + rel[2] * dz) / dist;
            if closing <= 0.0 {
                return false;
            }
            (dist - limit) / closing < Φ * median
        })
}

pub struct EnclosureField<'a> {
    pub config: &'a FieldConfig,
    pub medium: Option<&'a crate::media::MediumParams>,
    pub body_radius: Option<f64>,
    pub receiver_aperture: Option<f64>,
    pub channel_ref: Option<u8>,
    pub advection: f64,
}

pub struct AnchorEnvelope {
    pub vmax: f64,
    pub amax: f64,
    pub pad: f64,
    pub ttl: f64,
}

pub fn record_in_enclosure(
    presences: &[PresenceSample],
    p_r: Option<[f64; 3]>,
    t_r: f64,
    now: f64,
    field: EnclosureField<'_>,
    env: AnchorEnvelope,
) -> bool {
    let fc = field.config;
    let medium = field.medium;
    let body_radius = field.body_radius;
    let receiver_aperture = field.receiver_aperture;
    let advection = field.advection;
    let anchor_vmax = env.vmax;
    let anchor_amax = env.amax;
    let pad = env.pad;
    let effective_ttl = env.ttl;
    let Some(p_r) = p_r else {
        return true;
    };
    let age = (now - t_r).abs();
    if age > effective_ttl * 64.0 {
        return false;
    }
    let Some(channel_ref) = field.channel_ref else {
        return true;
    };
    if crate::mathematikerin::channel::descriptor_for_channel_ref(channel_ref).is_none() {
        return true;
    }
    let Some(front) = medium_reach(channel_ref, age, medium, advection)
        .or_else(|| signal_reach(channel_ref as f64, advection, age, fc.freq, fc.bin_width))
    else {
        return false;
    };
    let rho = enclosure_rho(anchor_vmax, anchor_amax, age, pad);
    presences
        .iter()
        .any(|&(_, px, py, pz, range, vx, vy, vz, _thrust, grid_step)| {
            let v_abs = (vx * vx + vy * vy + vz * vz).sqrt();
            let body_term = match body_radius {
                Some(r) => r.max(Φ * grid_step),
                None => Φ * grid_step,
            };
            let limit = front + rho + v_abs * age + body_term + range;
            let dx = p_r[0] - px;
            let dy = p_r[1] - py;
            let dz = p_r[2] - pz;
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            dist <= limit && receiver_aperture.is_none_or(|aperture| dist <= aperture)
        })
}

pub fn catalog_sample_in_enclosure(
    presences: &[PresenceSample],
    sample: &Sample,
    now: f64,
) -> bool {
    let fc = FieldConfig {
        key: sample.name.clone(),
        name: sample.name.clone(),
        band_id: None,
        tau: sample.tau,
        tau_src: crate::archivar::types::TauSource::Measured,
        unit: String::new(),
        freq: sample.freq,
        bin_width: sample.bin_width,
        fold: None,
        aperture: Aperture::None,
    };
    record_in_enclosure(
        presences,
        Some(sample.anchor_p0),
        sample.epoch,
        now,
        EnclosureField {
            config: &fc,
            medium: None,
            body_radius: None,
            receiver_aperture: None,
            channel_ref: sample.channel_ref.map(|c| c as u8),
            advection: sample.advection,
        },
        AnchorEnvelope {
            vmax: sample.anchor_vmax,
            amax: sample.anchor_amax,
            pad: 0.0,
            ttl: sample.tau,
        },
    )
}

pub fn body_in_enclosure(
    presences: &[PresenceSample],
    props: &BodyProperties,
    pos: [f64; 3],
    t_r: f64,
    now: f64,
) -> bool {
    let fc = FieldConfig {
        key: String::new(),
        name: String::new(),
        band_id: None,
        tau: f64::INFINITY,
        tau_src: crate::archivar::types::TauSource::Measured,
        unit: String::new(),
        freq: 0.0,
        bin_width: 0.0,
        fold: None,
        aperture: Aperture::None,
    };
    record_in_enclosure(
        presences,
        Some(pos),
        t_r,
        now,
        EnclosureField {
            config: &fc,
            medium: None,
            body_radius: Some(props.radius_m),
            receiver_aperture: None,
            channel_ref: force_id_of("gravity"),
            advection: SLOT_ABSENT,
        },
        AnchorEnvelope {
            vmax: 0.0,
            amax: 0.0,
            pad: 0.0,
            ttl: f64::INFINITY,
        },
    )
}

pub fn json_has_content(v: &JsonVal) -> bool {
    match v {
        JsonVal::Arr(arr) => !arr.is_empty() || arr.iter().any(json_has_content),
        JsonVal::Obj(map) => map.values().any(json_has_content),
        JsonVal::Null | JsonVal::Bool(_) | JsonVal::Str(_) | JsonVal::Num(_) => false,
    }
}

fn format_readable(fmt: &str) -> bool {
    matches!(
        fmt,
        "" | "json"
            | "universal"
            | "csv"
            | "csv_zip"
            | "csv_gz"
            | "free text"
            | "tap"
            | "votable"
            | "html"
            | "fits"
            | "pradan_ch2"
            | "tar_gz_yaml"
            | "tar_fits"
            | "asu-tsv"
            | "ndk"
    )
}

fn has_text_extract(extracts: &[Extract]) -> bool {
    extracts.iter().any(|e| {
        matches!(
            e,
            Extract::Rows { .. } | Extract::LastLine(_) | Extract::LastRow(_)
        )
    })
}

fn columnar_envelope(j: &JsonVal) -> Option<&Vec<JsonVal>> {
    let JsonVal::Obj(m) = j else {
        return None;
    };
    let JsonVal::Arr(data) = m.get("data")? else {
        return None;
    };
    let meta = m
        .get("metadata")
        .or_else(|| m.get("columns"))
        .or_else(|| m.get("parameters"))?;
    if !matches!(meta, JsonVal::Arr(_)) {
        return None;
    }
    Some(data)
}

fn json_has_keys(v: &JsonVal) -> bool {
    match v {
        JsonVal::Obj(m) => !m.is_empty(),
        JsonVal::Arr(a) => !a.is_empty(),
        _ => false,
    }
}

pub fn diagnose_no_samples(src: &SourceConfig, body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return "empty-response (empty body)".to_string();
    }
    let bytes = body.as_bytes();
    if bytes.starts_with(b"PK\x03\x04") {
        return "format-gap (zip archive body)".to_string();
    }
    let parsed = parse_json(body);
    match parsed {
        None => {
            if body.contains("<VOTABLE") {
                if body.contains("value=\"ERROR\"") {
                    "data-present (votable query status not OK)".to_string()
                } else if !body.contains("<DATA") {
                    "empty-response (votable region empty)".to_string()
                } else {
                    "format-gap (votable rows unread)".to_string()
                }
            } else if src.extracts.is_empty() && src.format != "universal" {
                "format-gap (no extract declared)".to_string()
            } else if !format_readable(&src.format) && !has_text_extract(&src.extracts) {
                format!(
                    "format-gap (declared format {} has no sweep reader)",
                    src.format
                )
            } else {
                "data-present (non-JSON body: HTML/XML/text)".to_string()
            }
        }
        Some(j) => {
            let mut arr_has_rows = false;
            let mut key_found = false;
            let mut declared_present = false;
            for ext in &src.extracts {
                match ext {
                    Extract::Map {
                        arr_path,
                        lat_key,
                        lon_key,
                        fields,
                        ..
                    } => {
                        let first = match jpath_val(&j, arr_path) {
                            Some(JsonVal::Arr(arr)) => {
                                if !arr.is_empty() {
                                    arr_has_rows = true;
                                }
                                declared_present = true;
                                arr.first()
                            }
                            Some(obj @ JsonVal::Obj(_)) => {
                                declared_present = true;
                                Some(obj)
                            }
                            _ => None,
                        };
                        if let Some(row) = first {
                            for fk in [lat_key.as_str(), lon_key.as_str()] {
                                if jpath_val(row, fk).is_some() {
                                    key_found = true;
                                }
                            }
                            for fc in fields {
                                if jpath_val(row, &fc.key).is_some() {
                                    key_found = true;
                                }
                            }
                        }
                    }
                    Extract::CelestialMap {
                        arr_path, fields, ..
                    }
                    | Extract::Flatten {
                        arr_path, fields, ..
                    }
                    | Extract::CmrPolygon {
                        arr_path, fields, ..
                    }
                    | Extract::CelestialPolygon {
                        arr_path, fields, ..
                    }
                    | Extract::KeplerMap {
                        arr_path, fields, ..
                    }
                    | Extract::ProfileMap {
                        arr_path, fields, ..
                    }
                    | Extract::EpnCore {
                        arr_path, fields, ..
                    } => {
                        match arr_path.as_str() {
                            "" | "." => {
                                if matches!(&j, JsonVal::Arr(_)) {
                                    declared_present = true;
                                }
                            }
                            p => {
                                if jpath_val(&j, p).is_some() {
                                    declared_present = true;
                                }
                            }
                        }
                        if let Some(JsonVal::Arr(arr)) = jpath_val(&j, arr_path)
                            && !arr.is_empty()
                        {
                            arr_has_rows = true;
                        }
                        for fc in fields {
                            if jpath_val(&j, &fc.key).is_some() {
                                key_found = true;
                            }
                        }
                    }
                    Extract::Rows { .. } | Extract::QuakeMlEvents { .. } => {
                        if json_has_content(&j) {
                            arr_has_rows = true;
                        }
                    }
                    Extract::GeojsonEvents { .. } => {
                        if let Some(JsonVal::Arr(arr)) = jpath_val(&j, "features") {
                            declared_present = true;
                            if !arr.is_empty() {
                                arr_has_rows = true;
                            }
                        }
                    }
                    Extract::Hapi(_) => match columnar_envelope(&j) {
                        Some(data) if !data.is_empty() => arr_has_rows = true,
                        Some(_) => declared_present = true,
                        None => {}
                    },
                    Extract::Field(FieldConfig { key, .. })
                    | Extract::First(FieldConfig { key, .. }, _)
                    | Extract::Last(FieldConfig { key, .. }, _)
                    | Extract::Count(FieldConfig { key, .. })
                    | Extract::Path(FieldConfig { key, .. })
                    | Extract::Deep(FieldConfig { key, .. })
                    | Extract::LastRow(FieldConfig { key, .. })
                    | Extract::ObjLast(FieldConfig { key, .. })
                    | Extract::Regex(FieldConfig { key, .. }) => {
                        if jpath_val(&j, key).is_some()
                            || jpath_val(
                                &j,
                                if let Some((p, _)) = key.rsplit_once('.') {
                                    p
                                } else {
                                    key
                                },
                            )
                            .is_some()
                        {
                            key_found = true;
                        }
                    }
                    Extract::LastObj(_, _, _, _)
                    | Extract::LastLine(_)
                    | Extract::XmlCount(_, _) => {
                        if json_has_content(&j) {
                            key_found = true;
                        }
                    }
                    Extract::Alerce(_) => {
                        if json_has_content(&j) {
                            key_found = true;
                        }
                    }
                    Extract::Volume { .. } => {}
                }
            }
            if let Some(data) = columnar_envelope(&j) {
                if !data.is_empty() {
                    "data-present (container array has rows but extract yielded nothing)"
                        .to_string()
                } else {
                    "empty-response (declared data container present but empty)".to_string()
                }
            } else if arr_has_rows {
                "data-present (container array has rows but extract yielded nothing)".to_string()
            } else if key_found {
                "data-present (keys exist but no rows extracted)".to_string()
            } else if declared_present {
                "empty-response (declared containers present but empty)".to_string()
            } else if json_has_content(&j) {
                "data-present (JSON has content but declared keys absent)".to_string()
            } else if json_has_keys(&j) {
                "data-present (JSON carries keys but none of the declared containers)".to_string()
            } else {
                "empty-response (JSON parsed but all containers empty)".to_string()
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum VoidClass {
    Key,
    Drift,
    Format,
    Quiet,
    Refused,
    Broken,
}

impl VoidClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            VoidClass::Key => "key-void",
            VoidClass::Drift => "drift-void",
            VoidClass::Format => "format-void",
            VoidClass::Quiet => "quiet-void",
            VoidClass::Refused => "refused",
            VoidClass::Broken => "broken",
        }
    }
}

pub struct VoidFinding {
    pub url: String,
    pub class: VoidClass,
    pub detail: String,
}

pub fn void_class(diag: &str) -> VoidClass {
    if diag.starts_with("format-gap") {
        VoidClass::Format
    } else if diag.starts_with("empty-response") {
        VoidClass::Quiet
    } else {
        VoidClass::Drift
    }
}

pub fn carries_coord_marker(url: &str) -> bool {
    COORD_MARKERS.iter().any(|m| url.contains(m))
}

pub fn civil_date(unix: u64) -> (i64, u32, u32) {
    let days = (unix / 86400) as i64;
    let z = days + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn date_str(unix: u64) -> String {
    let (y, m, d) = civil_date(unix);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

pub fn hour_str(unix: u64) -> String {
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        date_str(unix),
        (unix / 3600) % 24,
        (unix / 60) % 60,
        unix % 60
    )
}

pub fn month_abbr(m: u32) -> &'static str {
    [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(m - 1) as usize]
}

fn minute_iso(unix: u64) -> String {
    let (y, m, d) = civil_date(unix);
    let h = (unix / 3600) % 24;
    let min = (unix / 60) % 60;
    format!("{}-{:02}-{:02}T{:02}:{:02}:00", y, m, d, h, min)
}

fn day_of_year(y: i64, m: u32, d: u32) -> u32 {
    let cum = [0u32, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let base = if m > 0 { cum[(m - 1) as usize] } else { 0 };
    base + d + if leap && m > 2 { 1 } else { 0 }
}

pub fn time_markers(unix: u64) -> Vec<(&'static str, String)> {
    let (y, m, d) = civil_date(unix);
    let (yy, ym, yd) = civil_date(unix.saturating_sub(86400));
    let (tmy, tmm, tmd) = civil_date(unix.saturating_add(86400));
    let (wy, wm, wd) = civil_date(unix.saturating_sub(7 * 86400));
    let prev_y = civil_date(unix.saturating_sub(366 * 86400)).0;
    let yday = day_of_year(y, m, d);
    vec![
        ("{today}", date_str(unix)),
        ("{yesterday}", date_str(unix.saturating_sub(86400))),
        ("{tomorrow}", date_str(unix.saturating_add(86400))),
        ("{prev_year}", format!("{:04}", prev_y)),
        ("{week_ago}", format!("{}-{:02}-{:02}", wy, wm, wd)),
        ("{week_ago_nodashes}", format!("{}{:02}{:02}", wy, wm, wd)),
        ("{now}", minute_iso(unix)),
        ("{now_minus_1}", minute_iso(unix.saturating_sub(60))),
        ("{now_minus_2}", minute_iso(unix.saturating_sub(120))),
        ("{hour_ago}", minute_iso(unix.saturating_sub(3600))),
        ("{year}", y.to_string()),
        ("{year2}", format!("{:02}", y % 100)),
        ("{month}", m.to_string()),
        (
            "{prev_Mon}",
            month_abbr(if m == 1 { 12 } else { m - 1 }).to_string(),
        ),
        ("{day}", d.to_string()),
        ("{yday}", format!("{:03}", yday)),
        ("{hour}", format!("{:02}", (unix / 3600) % 24)),
        ("{minute}", format!("{:02}", (unix / 60) % 60)),
        ("{unix_now}", unix.to_string()),
        (
            "{unix_now_plus_3600}",
            (unix.saturating_add(3600)).to_string(),
        ),
        ("{today_yyyymmdd}", format!("{}_{:02}_{:02}", y, m, d)),
        ("{today_ymd}", format!("{}_{:02}_{:02}", y, m, d)),
        ("{today_nodashes}", format!("{}{:02}{:02}", y, m, d)),
        ("{yesterday_nodashes}", format!("{}{:02}{:02}", yy, ym, yd)),
        (
            "{tomorrow_nodashes}",
            format!("{}{:02}{:02}", tmy, tmm, tmd),
        ),
        ("{t_start}", date_str(unix.saturating_sub(86400))),
        ("{t_end}", date_str(unix)),
        ("{today_plus_365}", format!("{}-{:02}-{:02}", y + 1, m, d)),
    ]
}

pub fn apply_time_markers(template: &str, unix: u64) -> String {
    let mut url = template.to_string();
    for (key, value) in time_markers(unix) {
        if key == "{hour_ago}" && template.contains("{hour_ago}T") {
            url = url.replace(key, &date_str(unix.saturating_sub(3600)));
        } else {
            url = url.replace(key, &value);
        }
    }
    url
}

pub fn live_markers() -> Vec<(String, String)> {
    let unix = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs(),
        Err(_) => return Vec::new(),
    };
    let jd = unix as f64 / 86400.0 + 2440587.5;
    let mut out: Vec<(String, String)> = time_markers(unix)
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    out.push(("{jd_now}".into(), format!("{:.6}", jd)));
    out.push(("{jd_start}".into(), format!("{:.6}", jd - 1.0)));
    out.push(("{jd_end}".into(), format!("{:.6}", jd)));
    out
}

pub fn unresolved_key(template: &str, env: &HashMap<String, String>) -> Option<String> {
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        rest = &rest[start + 1..];
        let end = rest.find('}')?;
        let key = &rest[..end];
        let upper = key.to_uppercase();
        match env.get(key).or_else(|| env.get(&upper)) {
            Some(v) if !v.is_empty() => {}
            _ => return Some(key.to_string()),
        }
        rest = &rest[end + 1..];
    }
    None
}

pub fn live_sweep(
    env: &HashMap<String, String>,
    now: f64,
    lsk: &LeapSeconds,
    limit: usize,
) -> (usize, Vec<VoidFinding>) {
    let srcs = load_sources();
    let markers = live_markers();
    let mut ok = 0usize;
    let mut findings: Vec<VoidFinding> = Vec::new();
    let mut budget = limit;
    for s in srcs.iter() {
        if s.url.starts_with("https://github.com/local-cdn") {
            continue;
        }
        if s.fanout_cap > 0
            || s.format == "csv_zip"
            || s.format == "csv_gz"
            || s.format == "igra_zip"
            || s.format == "kernel_text"
        {
            continue;
        }
        if matches!(
            s.format.as_str(),
            "ephemeris_binary"
                | "orbit_bin"
                | "catalog_dastcom"
                | "netcdf"
                | "opendap"
                | "finals"
                | "ionex"
                | "rinex"
                | "cors_rinex"
                | "alerce"
                | "catalog_tycho"
                | "catalog_allwise_psd"
                | "wallaby_pdr2"
                | "hips3d"
                | "twomass_psc"
                | "astrometry_series"
                | "swarm_tec"
                | "spectral"
                | "xp_spectra"
                | "jwst_spectra"
                | "bl_narrowband"
                | "lightcurve"
                | "rpw_efield"
                | "goes_xrs"
                | "wind_waves"
                | "gong_modes"
                | "spk"
                | "reference"
                | "tar_gz_yaml"
                | "flac"
        ) {
            continue;
        }
        if carries_coord_marker(&s.url) {
            continue;
        }
        if budget == 0 {
            break;
        }
        budget -= 1;
        let mut url = s.url.clone();
        for (k, v) in &markers {
            url = url.replace(k, v);
        }
        if let Some(key) = unresolved_key(&url, env) {
            findings.push(VoidFinding {
                url: s.url.clone(),
                class: VoidClass::Key,
                detail: format!("marker {{{}}} absent in the environment", key),
            });
            continue;
        }
        let mut header_void = None;
        for (_, v) in &s.headers {
            if let Some(key) = unresolved_key(v, env) {
                header_void = Some(key);
                break;
            }
        }
        if let Some(key) = header_void {
            findings.push(VoidFinding {
                url: s.url.clone(),
                class: VoidClass::Key,
                detail: format!("header marker {{{}}} absent in the environment", key),
            });
            continue;
        }
        let url = resolve_secret(&url, env);
        let headers = render_headers(&s.headers, env);
        let body = match fetch_one(&url, None, &headers, s.ttl, Some(now)) {
            Some(b) => b,
            None => {
                let (class, detail) = match http_code(&url, &headers) {
                    Some(code) => (
                        VoidClass::Refused,
                        format!(
                            "host answers http {} — access state (4xx/5xx), body unusable; the source stays pending",
                            code
                        ),
                    ),
                    None => (
                        VoidClass::Broken,
                        "host unreachable (dns/connect/timeout) — dead candidate".into(),
                    ),
                };
                findings.push(VoidFinding {
                    url: s.url.clone(),
                    class,
                    detail,
                });
                continue;
            }
        };
        match extract(s, &body, now, lsk) {
            ExtractResult::Measurements(v) | ExtractResult::WithEphemeris(v, _) => {
                if v.is_empty() {
                    let diag = diagnose_no_samples(s, &body);
                    let class = void_class(&diag);
                    findings.push(VoidFinding {
                        url: s.url.clone(),
                        class,
                        detail: diag,
                    });
                } else {
                    ok += 1;
                }
            }
        }
    }
    (ok, findings)
}

pub struct FetchResult {
    pub source_idx: usize,
    pub channels: Vec<(Channel, FieldConfig)>,
    pub eph_update: Option<(String, BodyEphemeris)>,
    pub asteroid_samples: Vec<Sample>,
    pub star_samples: Vec<Sample>,
    pub curves: Option<Arc<CurveSet>>,
    pub spectral: Option<SpectralHash>,
    pub fetch_ok: bool,
    pub sample_ttl_override: Option<f64>,
}

pub fn rfc1123_to_unix(s: &str) -> Option<u64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 6 {
        return None;
    }
    let day: u32 = parts[1].parse().ok()?;
    let month = match parts[2] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let mut hms = parts[4].split(':');
    let hh: u64 = hms.next()?.parse().ok()?;
    let mm: u64 = hms.next()?.parse().ok()?;
    let ss: u64 = hms.next()?.parse().ok()?;
    let days = ymd_to_days(year, month, day)?;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

pub fn http_code(url: &str, headers: &[(String, String)]) -> Option<u16> {
    let mut cmd = Command::new("curl");
    cmd.arg("-s")
        .arg("-o")
        .arg("/dev/null")
        .arg("-w")
        .arg("%{http_code}")
        .arg("-L")
        .arg("-g")
        .arg("-m")
        .arg("20")
        .arg("--connect-timeout")
        .arg("10");
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{}: {}", k, v));
    }
    append_ca(&mut cmd);
    cmd.arg(url);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout);
    s.trim().parse::<u16>().ok().filter(|c| *c > 0)
}

fn cdn_last_modified(url: &str) -> Option<String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-s")
        .arg("-I")
        .arg("-L")
        .arg("-m")
        .arg(CONNECT_BOUND_S.to_string());
    append_ca(&mut cmd);
    cmd.arg(url);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let head = String::from_utf8_lossy(&output.stdout).to_string();
    extract_header(&head, "last-modified")
}

pub fn cdn_last_modified_age(url: &str) -> Option<u64> {
    let lm = cdn_last_modified(url)?;
    let asset_ts = rfc1123_to_unix(&lm)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(now.as_secs().saturating_sub(asset_ts))
}

pub fn cdn_fresh_age(cdn_url: &str, ttl: u64) -> Option<u64> {
    cdn_last_modified_age(cdn_url).filter(|age| *age < ttl)
}

pub fn cdn_fresh(cdn_url: &str, ttl: u64) -> bool {
    cdn_fresh_age(cdn_url, ttl).is_some()
}

pub fn url_has_fixed_window(template: &str) -> bool {
    let b = template.as_bytes();
    let mut i = 0;
    while i + 10 <= b.len() {
        if b[i].is_ascii_digit()
            && b[i + 1].is_ascii_digit()
            && b[i + 2].is_ascii_digit()
            && b[i + 3].is_ascii_digit()
            && b[i + 4] == b'-'
            && b[i + 5].is_ascii_digit()
            && b[i + 6].is_ascii_digit()
            && b[i + 7] == b'-'
            && b[i + 8].is_ascii_digit()
            && b[i + 9].is_ascii_digit()
        {
            return true;
        }
        i += 1;
    }
    false
}

fn hapi_query_value<'a>(url: &'a str, name: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    let query = query.split('#').next()?;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then_some(value)
    })
}

fn hapi_query_set(url: &str, name: &str, value: &str) -> Option<String> {
    let (head, rest) = url.split_once('?')?;
    let (query, fragment) = match rest.split_once('#') {
        Some((q, f)) => (q, format!("#{f}")),
        None => (rest, String::new()),
    };
    let mut found = false;
    let mut out = String::with_capacity(url.len() + value.len());
    out.push_str(head);
    out.push('?');
    for (i, pair) in query.split('&').enumerate() {
        if i > 0 {
            out.push('&');
        }
        match pair.split_once('=') {
            Some((key, _)) if key == name => {
                out.push_str(key);
                out.push('=');
                out.push_str(value);
                found = true;
            }
            _ => out.push_str(pair),
        }
    }
    if !found {
        return None;
    }
    out.push_str(&fragment);
    Some(out)
}

fn hapi_iso_seconds(s: &str) -> Option<u64> {
    crate::archivar::hapi_csv::parse_iso_seconds(s)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v as u64)
}

fn hapi_time_text(unix: u64, original: &str) -> String {
    if original.contains('T') {
        hour_str(unix)
    } else {
        date_str(unix)
    }
}

fn hapi_stop_date(info_json: Option<&str>) -> Option<u64> {
    let parsed = crate::archivar::json::parse_json(info_json?)?;
    let crate::archivar::json::JsonVal::Obj(map) = parsed else {
        return None;
    };
    match map.get("stopDate")? {
        crate::archivar::json::JsonVal::Str(s) => hapi_iso_seconds(s),
        _ => None,
    }
}

pub fn hapi_bound_window(url: &str, now: Option<u64>, info_json: Option<&str>) -> String {
    let url = match now {
        Some(unix) if url.contains('{') => {
            let mut resolved = url.to_string();
            for (key, value) in time_markers(unix) {
                resolved = resolved.replace(key, &value);
            }
            resolved
        }
        _ => url.to_string(),
    };
    match hapi_stop_date(info_json) {
        Some(stop_date) => hapi_clamp_stop(url, now, stop_date),
        None => url,
    }
}

fn hapi_clamp_stop(url: String, now: Option<u64>, stop_date: u64) -> String {
    let path = url.split('?').next().unwrap_or(&url);
    if !path.contains("/hapi/data") {
        return url;
    }
    let stop_bound = match now {
        Some(n) => n.min(stop_date),
        None => stop_date,
    };
    for (start_key, stop_key) in [("start", "stop"), ("time.min", "time.max")] {
        let (Some(start_text), Some(stop_text)) = (
            hapi_query_value(&url, start_key),
            hapi_query_value(&url, stop_key),
        ) else {
            continue;
        };
        let (Some(start), Some(stop)) = (hapi_iso_seconds(start_text), hapi_iso_seconds(stop_text))
        else {
            continue;
        };
        let new_stop = stop.min(stop_bound);
        let window = stop.saturating_sub(start);
        let new_start = if start >= new_stop {
            new_stop.saturating_sub(window)
        } else {
            start
        };
        if new_stop == stop && new_start == start {
            return url;
        }
        let Some(bounded) = hapi_query_set(&url, stop_key, &hapi_time_text(new_stop, stop_text))
        else {
            return url;
        };
        let Some(bounded) =
            hapi_query_set(&bounded, start_key, &hapi_time_text(new_start, start_text))
        else {
            return url;
        };
        return bounded;
    }
    url
}

fn hapi_stop_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, u64>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn hapi_dataset_stop(info_url: &str) -> Option<u64> {
    if let Ok(cache) = hapi_stop_cache().lock()
        && let Some(stop) = cache.get(info_url)
    {
        return Some(*stop);
    }
    let info = fetch_raw_probe(info_url, None, &[])?;
    let stop = hapi_stop_date(Some(&info))?;
    if let Ok(mut cache) = hapi_stop_cache().lock() {
        cache.insert(info_url.to_string(), stop);
    }
    Some(stop)
}

fn hapi_dataset_url(url: &str, now: Option<u64>) -> String {
    let path = url.split('?').next().unwrap_or(url);
    if !path.contains("/hapi/data") {
        return url.to_string();
    }
    let Some(info_url) = super::port::hapi_info_url(url) else {
        return url.to_string();
    };
    let Some(stop) = hapi_dataset_stop(&info_url) else {
        return url.to_string();
    };
    hapi_clamp_stop(url.to_string(), now, stop)
}

pub fn fetch_one_with_age(
    url: &str,
    body: Option<&str>,
    headers: &[(String, String)],
    ttl: u64,
    now: Option<f64>,
) -> Option<(String, Option<u64>)> {
    let bounded = hapi_dataset_url(url, now.map(|n| n.max(0.0) as u64));
    let url = bounded.as_str();
    if let Some(netloc) = extract_netloc(url) {
        let name = source_name_from_url(url);
        if !name.is_empty() {
            let cache_path = cache_path_for(netloc, &name);
            if now.is_some_and(|n| cache_fresh_at(&cache_path, ttl, n))
                && let Ok(cached) = std::fs::read_to_string(&cache_path)
            {
                return Some((cached, None));
            }
        }
    }
    let live = fetch_raw(url, body, headers);
    if let Some(ref r) = live
        && let Some(netloc) = extract_netloc(url)
    {
        let name = source_name_from_url(url);
        if !name.is_empty() {
            let cache_path = cache_path_for(netloc, &name);
            if let Some(parent) = std::path::Path::new(&cache_path).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(&cache_path, r.as_bytes()) {
                Ok(()) => {
                    if let Some(n) = now {
                        write_epoch_stamp(&cache_path, n);
                    }
                }
                Err(_) => {
                    eprintln!("cache {}: write void — refetch next cycle", cache_path)
                }
            }
        }
    }
    live.map(|l| (l, None))
}

pub fn fetch_one(
    url: &str,
    body: Option<&str>,
    headers: &[(String, String)],
    ttl: u64,
    now: Option<f64>,
) -> Option<String> {
    fetch_one_with_age(url, body, headers, ttl, now).map(|(b, _)| b)
}

pub fn cache_root() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("OMEGAFLOW_CACHE") {
        return std::path::PathBuf::from(dir);
    }
    if let Ok(dir) = std::env::var("OMEGAFLOW_STATE") {
        return std::path::PathBuf::from(dir).join("archivar_cache");
    }
    if let Ok(dir) = std::env::var("OMEGAFLOW_ZUSTAND") {
        return std::path::PathBuf::from(dir).join("archivar_cache");
    }
    if let Ok(dir) = std::env::var("OMEGAFLOW_WORK") {
        return std::path::PathBuf::from(dir)
            .join("state")
            .join("archivar_cache");
    }
    if let Ok(home) = std::env::var("HOME") {
        return std::path::PathBuf::from(home)
            .join(".cache")
            .join("omegaflow")
            .join("archivar");
    }
    std::env::temp_dir().join("omegaflow-archivar-cache")
}

pub fn cache_path_for(netloc: &str, name: &str) -> String {
    cache_root()
        .join(netloc)
        .join(format!("{name}.json"))
        .to_string_lossy()
        .into_owned()
}

pub fn content_dir() -> std::path::PathBuf {
    cache_root().join("content")
}

pub fn content_cache(name: &str) -> String {
    let root = content_dir();
    let _ = std::fs::create_dir_all(&root);
    root.join(name).to_string_lossy().into_owned()
}

pub fn cache_fresh(path: &str, ttl: u64) -> bool {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    let modified = match meta.modified() {
        Ok(m) => m,
        Err(_) => return false,
    };
    match std::time::SystemTime::now().duration_since(modified) {
        Ok(age) => age.as_secs() < ttl,
        Err(_) => false,
    }
}

pub fn cache_fresh_at(path: &str, ttl: u64, t_presence: f64) -> bool {
    match read_epoch_stamp(path) {
        Some(epoch) => (t_presence - epoch).abs() < ttl as f64,
        None => false,
    }
}

pub fn read_epoch_stamp(path: &str) -> Option<f64> {
    let stamp_path = format!("{}.epoch", path);
    std::fs::read_to_string(stamp_path)
        .ok()
        .and_then(|t| t.trim().parse::<f64>().ok())
}

pub fn write_epoch_stamp(path: &str, epoch: f64) {
    let stamp_path = format!("{}.epoch", path);
    if std::fs::write(&stamp_path, epoch.to_string()).is_err() {
        eprintln!(
            "cache {}: epoch stamp write void — refetch next cycle",
            path
        );
    }
}

fn cdn_stamp_path(path: &str) -> String {
    format!("{path}.cdn")
}

pub fn write_cdn_stamp(path: &str, url: &str) {
    let Some(lm) = cdn_last_modified(url) else {
        return;
    };
    if std::fs::write(cdn_stamp_path(path), lm).is_err() {
        eprintln!("cache {}: cdn stamp write void — recheck next cycle", path);
    }
}

pub fn cache_fresh_cdn(path: &str, ttl: u64, _url: &str) -> bool {
    cache_fresh(path, ttl)
}

pub fn machine_now_tdb() -> Option<f64> {
    embedded_lsk().and_then(|l| l.system_now_tdb())
}

pub fn is_leap(y: u32) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
}

pub fn load_env() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    for name in &[".env", ".secrets.local"] {
        if let Ok(content) = std::fs::read_to_string(state_asset(name)) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some(eq) = line.find('=') {
                    let key = line[..eq].trim().to_string();
                    let val = line[eq + 1..].trim().to_string();
                    env.entry(key).or_insert(val);
                }
            }
        }
    }
    env
}

pub fn resolve_secret(url: &str, env: &HashMap<String, String>) -> String {
    let mut result = String::with_capacity(url.len());
    let mut rest = url;
    while let Some(start) = rest.find('{') {
        result.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        if let Some(end) = rest.find('}') {
            let key = &rest[..end];
            let upper = key.to_uppercase();
            match env.get(key).or_else(|| env.get(&upper)) {
                Some(val) => result.push_str(val),
                None => eprintln!("env marker {{{}}} absent — substituting void", key),
            }
            rest = &rest[end + 1..];
        } else {
            result.push('{');
        }
    }
    result.push_str(rest);
    result
}

pub fn redact_secret(url: &str) -> String {
    const SECRET_PARAMS: &[&str] = &[
        "token",
        "key",
        "apikey",
        "api_key",
        "access_token",
        "password",
        "secret",
    ];
    let Some(q) = url.find('?') else {
        return url.to_string();
    };
    let (head, query) = url.split_at(q + 1);
    let mut out = String::from(head);
    let mut first = true;
    for pair in query.split('&') {
        if !first {
            out.push('&');
        }
        first = false;
        match pair.split_once('=') {
            Some((name, _)) if SECRET_PARAMS.iter().any(|s| name.eq_ignore_ascii_case(s)) => {
                out.push_str(name);
                out.push_str("=***");
            }
            _ => out.push_str(pair),
        }
    }
    out
}

pub fn secret_resolves_void(template: &str, env: &HashMap<String, String>) -> bool {
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('}') else {
            return false;
        };
        let key = &rest[..end];
        let upper = key.to_uppercase();
        match env.get(key).or_else(|| env.get(&upper)) {
            Some(v) if !v.is_empty() => {}
            _ => return true,
        }
        rest = &rest[end + 1..];
    }
    false
}

pub fn url_has_template(url: &str) -> bool {
    let mut rest = url;
    while let Some(start) = rest.find('{') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('}') else {
            return false;
        };
        if rest[..end].chars().any(|c| c.is_ascii_lowercase()) {
            return true;
        }
        rest = &rest[end + 1..];
    }
    false
}

pub fn url_is_fanout(url: &str) -> bool {
    url.contains("{station}") || url.contains("{nearest_station}")
}

pub fn frame_anchor(frame: &Frame) -> Option<(f64, f64)> {
    match frame {
        Frame::Surface { lat, lon, .. } => Some((*lat, *lon)),
        _ => None,
    }
}

pub fn json_has_key_ci(val: &JsonVal, target: &str) -> bool {
    match val {
        JsonVal::Obj(map) => {
            map.keys().any(|k| k.eq_ignore_ascii_case(target))
                || map.values().any(|v| json_has_key_ci(v, target))
        }
        JsonVal::Arr(arr) => arr.iter().any(|v| json_has_key_ci(v, target)),
        _ => false,
    }
}

#[cfg(test)]
mod cache_root_tests {
    use super::*;

    #[test]
    fn cache_root_resolves_and_serves() {
        let state = crate::temp_path("omegaflow_cache_root_state");
        let state_root = std::path::PathBuf::from(state).join("archivar_cache");

        unsafe {
            std::env::set_var("OMEGAFLOW_ZUSTAND", state);
        }
        assert_eq!(
            cache_root(),
            state_root,
            "the cache root honors OMEGAFLOW_ZUSTAND"
        );

        unsafe {
            std::env::remove_var("OMEGAFLOW_ZUSTAND");
            std::env::remove_var("OMEGAFLOW_WORK");
            std::env::remove_var("OMEGAFLOW_CACHE");
            std::env::set_var("HOME", "/home/probe");
        }
        assert_eq!(
            cache_root(),
            std::path::PathBuf::from("/home/probe/.cache/omegaflow/archivar"),
            "without a work root the cache lives in the user cache, never in the repository"
        );

        unsafe {
            std::env::set_var("OMEGAFLOW_ZUSTAND", state);
        }
        let path = cache_path_for("example.com", "sample_source");
        assert_eq!(
            path,
            state_root
                .join("example.com/sample_source.json")
                .to_string_lossy(),
            "the path joins netloc and name under the state root"
        );
        let parent = std::path::Path::new(&path).parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&parent).unwrap();
        let body = "{\"measured\":true}";
        std::fs::write(&path, body).unwrap();
        let stamp_path = format!("{path}.epoch");
        std::fs::write(&stamp_path, "8.0e8").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            body,
            "the written cache reads back intact"
        );
        assert!(
            cache_fresh_at(&path, 3600, 8.0e8 + 100.0),
            "the freshly written cache serves within its ttl"
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&stamp_path);
        unsafe {
            std::env::remove_var("OMEGAFLOW_ZUSTAND");
        }
    }
}

#[cfg(test)]
mod cdn_cache_tests {
    use super::*;

    #[test]
    fn cache_fresh_cdn_falls_back_to_mtime_for_non_cdn_urls() {
        let path = std::env::temp_dir().join("omegaflow_cdn_fallback_test.bin");
        let path = path.to_str().unwrap();
        let _ = std::fs::remove_file(path);
        assert!(
            !cache_fresh_cdn(path, 3600, "https://example.com/plain.bin"),
            "an absent cache is not fresh"
        );
        std::fs::write(path, b"bytes").unwrap();
        assert!(
            cache_fresh_cdn(path, 3600, "https://example.com/plain.bin"),
            "a freshly written non-cdn cache serves within ttl"
        );
        assert!(
            !cache_fresh_cdn(path, 0, "https://example.com/plain.bin"),
            "a zero ttl closes the gate"
        );
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod ca_bundle_tests {
    use super::*;

    #[test]
    fn append_ca_reads_the_configured_bundle() {
        let path = std::env::temp_dir().join("omegaflow_ca_bundle_test.pem");
        let path = path.to_str().unwrap();
        std::fs::write(path, b"-----BEGIN CERTIFICATE-----\n").unwrap();
        unsafe {
            std::env::set_var("OMEGAFLOW_CA_BUNDLE", path);
        }
        let mut cmd = Command::new("curl");
        append_ca(&mut cmd);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["--cacert".to_string(), path.to_string()]);
        unsafe {
            std::env::set_var("OMEGAFLOW_CA_BUNDLE", "/nonexistent/bundle.pem");
        }
        let mut cmd = Command::new("curl");
        append_ca(&mut cmd);
        assert_eq!(cmd.get_args().count(), 0);
        unsafe {
            std::env::remove_var("OMEGAFLOW_CA_BUNDLE");
        }
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod marker_tests {
    use super::*;

    #[test]
    fn month_abbr_names_all_twelve_months() {
        assert_eq!(month_abbr(1), "Jan");
        assert_eq!(month_abbr(8), "Aug");
        assert_eq!(month_abbr(12), "Dec");
    }

    #[test]
    fn prev_mon_marker_is_the_previous_calendar_month() {
        let markers = live_markers();
        let cur: u32 = markers
            .iter()
            .find(|(k, _)| k == "{month}")
            .map(|(_, v)| v.parse().unwrap())
            .unwrap();
        let prev = markers
            .iter()
            .find(|(k, _)| k == "{prev_Mon}")
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert_eq!(prev, month_abbr(if cur == 1 { 12 } else { cur - 1 }));
    }

    #[test]
    #[ignore = "the register lives in the workshop tree; the pairing defect it points at is in research/specs/register-source-pairing.md"]
    fn dart_sources_are_registered() {
        let srcs = crate::archivar::load_sources();
        assert!(
            srcs.iter()
                .any(|s| s.url == "https://www.ndbc.noaa.gov/data/realtime2/21414.dart"),
            "live dart source absent"
        );
        assert!(
            srcs.iter()
                .any(|s| s.url == "https://www.ndbc.noaa.gov/data/dart/{prev_Mon}/21414.txt"),
            "archive dart source absent"
        );
    }
}

#[cfg(test)]
mod hapi_window_tests {
    use super::*;

    fn unix_at(y: i64, m: i64, d: i64, h: u64) -> u64 {
        crate::archivar::lsk::days_from_civil(y, m, d).unwrap() as u64 * 86400 + h * 3600
    }

    fn imag_url() -> &'static str {
        "https://imag-data.bgs.ac.uk/GIN_V1/hapi/data?id=ABC/best-avail/PT1M/xyzf&start={week_ago}T00:00:00Z&stop={now}Z&format=json"
    }

    fn cdaweb_url() -> &'static str {
        "https://cdaweb.gsfc.nasa.gov/hapi/data?id=OMNI2_H0_MRG1HR&time.min={week_ago}T00:00:00Z&time.max={now}Z&parameters=BX_GSE1800&format=json"
    }

    #[test]
    fn hapi_window_clamps_stop_to_the_dataset_stop() {
        let now = unix_at(2026, 10, 23, 12);
        let bounded = hapi_bound_window(
            imag_url(),
            Some(now),
            Some(r#"{"id":"ABC","stopDate":"2026-10-20T00:00:00.000Z"}"#),
        );
        assert_eq!(
            hapi_query_value(&bounded, "stop"),
            Some("2026-10-20T00:00:00Z"),
            "stop settles on stopDate, not on now"
        );
        assert_eq!(
            hapi_query_value(&bounded, "start"),
            Some("2026-10-16T00:00:00Z"),
            "a start before the bounded stop stays put"
        );
        assert!(bounded.contains("id=ABC/best-avail/PT1M/xyzf"));
        assert!(bounded.contains("format=json"));
    }

    #[test]
    fn hapi_window_shifts_start_back_by_the_rendered_length() {
        let now = unix_at(2026, 10, 23, 12);
        let bounded = hapi_bound_window(
            cdaweb_url(),
            Some(now),
            Some(r#"{"stopDate":"2026-10-15T00:00:00Z"}"#),
        );
        let start = hapi_iso_seconds(hapi_query_value(&bounded, "time.min").unwrap()).unwrap();
        let stop = hapi_iso_seconds(hapi_query_value(&bounded, "time.max").unwrap()).unwrap();
        assert_eq!(stop, unix_at(2026, 10, 15, 0));
        assert_eq!(
            stop - start,
            now - unix_at(2026, 10, 16, 0),
            "the window keeps its rendered length"
        );
        assert_eq!(
            hapi_query_value(&bounded, "time.min"),
            Some("2026-10-07T12:00:00Z")
        );
        assert!(bounded.contains("parameters=BX_GSE1800"));
    }

    #[test]
    fn hapi_window_without_info_stays_as_rendered() {
        let now = unix_at(2026, 10, 23, 12);
        for info in [None, Some(r#"{"stopDate":"void"}"#), Some("{}")] {
            let bounded = hapi_bound_window(imag_url(), Some(now), info);
            assert_eq!(
                hapi_query_value(&bounded, "stop"),
                Some("2026-10-23T12:00:00Z"),
                "a missing or invalid stopDate leaves the window untouched"
            );
            assert_eq!(
                hapi_query_value(&bounded, "start"),
                Some("2026-10-16T00:00:00Z")
            );
        }
    }

    #[test]
    fn hapi_info_url_keeps_the_route_prefix() {
        assert_eq!(
            super::super::port::hapi_info_url(imag_url()).as_deref(),
            Some("https://imag-data.bgs.ac.uk/GIN_V1/hapi/info?id=ABC/best-avail/PT1M/xyzf")
        );
        assert_eq!(
            super::super::port::hapi_info_url(cdaweb_url()).as_deref(),
            Some("https://cdaweb.gsfc.nasa.gov/hapi/info?id=OMNI2_H0_MRG1HR")
        );
    }
}

#[cfg(test)]
mod machine_now_tdb_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn machine_now_tdb_tracks_the_standard_tt_epoch() {
        let before = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock is after 1970")
            .as_secs_f64();
        let tdb = machine_now_tdb().expect("the clock resolves to TDB");
        let after = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock is after 1970")
            .as_secs_f64();
        let lsk = embedded_lsk().expect("embedded leap-second kernel");
        let leap = lsk.leap_at(before).expect("the current leap second");
        let want_lo = before + 32.184 + leap - super::J2000_UNIX_OFFSET - 2.0e-3;
        let want_hi = after + 32.184 + leap - super::J2000_UNIX_OFFSET + 2.0e-3;
        assert!(
            tdb >= want_lo && tdb <= want_hi,
            "machine_now_tdb {tdb} outside TT + periodic bound [{want_lo}, {want_hi}]"
        );
    }
}
