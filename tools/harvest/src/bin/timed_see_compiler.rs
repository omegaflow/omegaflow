use omegaflow::archivar::asset_path::compiled;
use omegaflow::archivar::timed_see;
use std::env;
use std::fs;

const NETLOC: &str = "lasp.colorado.edu";
const BASE: &str = "https://lasp.colorado.edu/data/timed_see/spwx";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn positional_source(args: &[String]) -> Option<String> {
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        if matches!(a.as_str(), "--source" | "--year" | "--out") {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        return Some(a.clone());
    }
    None
}

fn read_source(source: &str) -> Result<Vec<u8>, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let out = std::process::Command::new("curl")
            .args(["-sSfL", "--retry", "3", "--max-time", "300", source])
            .output()
            .map_err(|e| format!("{source}: curl void ({e})"))?;
        if !out.status.success() {
            return Err(format!(
                "{source}: fetch void ({})",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(out.stdout)
    } else {
        fs::read(source).map_err(|e| format!("{source}: read void ({e})"))
    }
}

fn source_version(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("; Version:")
            .map(|v| v.trim().to_string())
    })
}

fn run(args: &[String]) -> Result<(), String> {
    let explicit = arg_value(args, "--source").or_else(|| positional_source(args));
    let (source, year) = match explicit {
        Some(s) => {
            let year = arg_value(args, "--year").and_then(|v| v.parse::<i64>().ok());
            (s, year)
        }
        None => {
            let Some(year) = arg_value(args, "--year").and_then(|v| v.parse::<i64>().ok()) else {
                return Err(
                    "--year <YYYY> absent — the source year is named, never defaulted".into(),
                );
            };
            (format!("{BASE}/{year}_TIMED_SEE_obs.dat"), Some(year))
        }
    };
    let out = match arg_value(args, "--out") {
        Some(v) => v,
        None => {
            let name = match year {
                Some(y) => format!("timed_see_{y}.dat"),
                None => "timed_see.dat".to_string(),
            };
            let path = compiled(NETLOC, &name);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            path.to_string_lossy().into_owned()
        }
    };
    let bytes = read_source(&source)?;
    let text = String::from_utf8_lossy(&bytes);
    let Some(records) = timed_see::parse_series(&text) else {
        return Err(format!(
            "{source}: no records — the raw file stays unwritten"
        ));
    };
    let rows = text
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with(';') && t.split_whitespace().count() >= 20
        })
        .count();
    let version = source_version(&text);
    if let Some(parent) = std::path::Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&out, &bytes).map_err(|e| format!("{out}: write void ({e})"))?;
    let (t0, _, _) = records[0];
    let (t1, _, _) = records[records.len() - 1];
    eprintln!(
        "{out}: {} records ({} B) from {} rows, version {}, epoch_tdb {:.0}..{:.0}",
        records.len(),
        bytes.len(),
        rows,
        version.as_deref().unwrap_or("absent"),
        t0,
        t1
    );
    if let Some(year) = year {
        eprintln!("{source}: year {year}");
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "usage: timed_see_compiler <YYYY_TIMED_SEE_obs.dat> [--out <dat>] [--year 2026] [--source <path|url>]"
        );
        return;
    }
    if let Err(e) = run(&args) {
        eprintln!("timed_see: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_line_is_read() {
        assert_eq!(
            source_version("; Data_list: x\n; Version: 012\n"),
            Some("012".to_string())
        );
        assert_eq!(source_version("; Data_list: x\n"), None);
    }
}
