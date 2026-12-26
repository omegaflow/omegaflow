use omegaflow::archivar::fmi::{GIC_BASE, GIC_FIRST_YEAR, GIC_LAST_YEAR, gic_year_file};
use omegaflow::cdn::keep_local;
use std::path::{Path, PathBuf};
use std::process::Command;

const NETLOC: &str = "space.fmi.fi";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn download(url: &str) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .arg("-sSLf")
        .arg("--retry")
        .arg("3")
        .arg("--max-time")
        .arg("300")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        eprintln!(
            "fetch {}: {}",
            url,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn file_name(url: &str) -> Option<String> {
    url.split('/')
        .next_back()
        .map(|s| s.split('?').next().unwrap_or(s))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out_dir = match arg_value(&args, "--out-dir") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from("data/space.fmi.fi/fmi_gic_man_ascii"),
    };
    let year_arg = arg_value(&args, "--year");
    let url_arg = arg_value(&args, "--url");
    let urls: Vec<String> = match (&url_arg, &year_arg) {
        (Some(u), _) => vec![u.clone()],
        (None, Some(y)) => match y.parse::<i64>() {
            Ok(y) if (GIC_FIRST_YEAR..=GIC_LAST_YEAR).contains(&y) => {
                vec![format!("{GIC_BASE}/{}", gic_year_file(y))]
            }
            Ok(y) => {
                eprintln!(
                    "--year {y} outside the published archive {GIC_FIRST_YEAR}..={GIC_LAST_YEAR}"
                );
                std::process::exit(1);
            }
            Err(_) => {
                eprintln!("--year {y} parses void");
                std::process::exit(1);
            }
        },
        (None, None) => (GIC_FIRST_YEAR..=GIC_LAST_YEAR)
            .map(|y| format!("{GIC_BASE}/{}", gic_year_file(y)))
            .collect(),
    };
    if std::fs::create_dir_all(&out_dir).is_err() {
        eprintln!("create {} returned void", out_dir.display());
        std::process::exit(1);
    }
    let mut written = 0usize;
    let mut bytes_total = 0usize;
    for url in &urls {
        let Some(file) = file_name(url) else {
            eprintln!("{url}: no raw file name");
            continue;
        };
        let Some(bytes) = download(url) else {
            eprintln!("{url}: download void — the year stays unharvested");
            continue;
        };
        let path: PathBuf = out_dir.join(&file);
        if std::fs::write(&path, &bytes).is_err() {
            eprintln!("write {} returned void", path.display());
            std::process::exit(1);
        }
        written += 1;
        bytes_total += bytes.len();
        if ci_mode && !keep_local(NETLOC, path.to_string_lossy().as_ref()) {
            std::process::exit(1);
        }
    }
    if written == 0 {
        eprintln!("fmi_gic: no raw archive written (0 honored)");
        std::process::exit(1);
    }
    eprintln!(
        "{}: {written} raw archive file(s), {bytes_total} bytes copied verbatim",
        Path::new(&out_dir).display()
    );
}
