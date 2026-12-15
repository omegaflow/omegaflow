use std::fs;
use std::path::Path;
use std::process::Command;

use omegaflow::sha256::sha256_raw;
use omegaflow::sha256::hex;

fn fetch(url: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let run = |insecure: bool| {
        let mut cmd = Command::new("curl");
        cmd.args([
            "-sSfL",
            "--retry",
            "2",
            "--retry-delay",
            "2",
            "--retry-all-errors",
            "--max-time",
            "300",
            "-A",
            "Mozilla/5.0",
        ]);
        if insecure {
            cmd.arg("-k");
        }
        cmd.arg(url).output()
    };
    let out = run(false)?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let first_err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if first_err.contains("certificate") {
        let retry = run(true)?;
        if retry.status.success() {
            return Ok(retry.stdout);
        }
        return Err(format!(
            "fetch {url}: {}",
            String::from_utf8_lossy(&retry.stderr).trim()
        )
        .into());
    }
    Err(format!("fetch {url}: {first_err}").into())
}

fn tree_sha256(root: &Path) -> Result<(String, u64, usize), Box<dyn std::error::Error>> {
    let mut files: Vec<String> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path
                    .strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                files.push(rel);
            }
        }
    }
    files.sort();
    let mut bytes = 0u64;
    let mut feed: Vec<u8> = Vec::new();
    for rel in &files {
        let data = fs::read(root.join(rel))?;
        bytes += data.len() as u64;
        feed.extend_from_slice(rel.as_bytes());
        feed.push(0);
        feed.extend_from_slice(&sha256_raw(&data));
    }
    Ok((hex(&sha256_raw(&feed)), bytes, files.len()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let table = args.get(1).ok_or("artifacts table absent")?;
    let root = args.get(2).map(String::as_str).unwrap_or(".");

    let text = fs::read_to_string(table)?;
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().ok_or("header absent")?.split('\t').collect();
    let col = |name: &str| -> Result<usize, String> {
        header
            .iter()
            .position(|h| *h == name)
            .ok_or(format!("column {name} absent"))
    };
    let c_id = col("artifact_id")?;
    let c_role = col("role")?;
    let c_path = col("path")?;
    let c_bytes = col("bytes")?;
    let c_sha = col("sha256")?;

    let mut checked = 0usize;
    let mut wrong = 0usize;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let id = f[c_id];
        let role = f[c_role];
        let raw_path = f[c_path];
        let remote = raw_path.starts_with("http://") || raw_path.starts_with("https://");
        let path = Path::new(root).join(raw_path);
        let bytes: u64 = f[c_bytes].parse()?;
        let listed = f[c_sha].trim();
        checked += 1;

        if !remote && !path.exists() {
            println!("{id} {role}: bytes absent at {raw_path}");
            wrong += 1;
            continue;
        }

        let (digest, size, files) = if remote {
            let data = match fetch(raw_path) {
                Ok(data) => data,
                Err(err) => {
                    println!("{id} {role}: {err}");
                    wrong += 1;
                    continue;
                }
            };
            let n = data.len() as u64;
            (hex(&sha256_raw(&data)), n, 1usize)
        } else if path.is_dir() {
            tree_sha256(&path)?
        } else {
            let data = fs::read(&path)?;
            let n = data.len() as u64;
            (hex(&sha256_raw(&data)), n, 1usize)
        };

        let locus = if remote { "remote" } else { "on disk" };
        let mut ok = true;
        if size != bytes {
            println!("{id} {role}: bytes {size} {locus}, {bytes} listed");
            ok = false;
        }
        if digest != listed {
            println!("{id} {role}: sha256 {digest} {locus}, {listed} listed");
            ok = false;
        }
        if ok {
            println!("{id} {role}: {size} B in {files} file(s), sha256 {digest}");
        } else {
            wrong += 1;
        }
    }
    println!("checked {checked} artifacts, {wrong} mismatches");
    if wrong > 0 {
        std::process::exit(1);
    }
    Ok(())
}
