use omegaflow::archivar::asset_path::compiled;
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::kpvt_synoptic::{parse_epoch, parse_raw_with};
use omegaflow::cdn::keep_local;
use omegaflow::lsk::LeapSeconds;
use omegaflow::sha256::sha256_hex;

const NETLOC: &str = "nispdata.nso.edu";
const DEFAULT_OUT: &str = "kpvt_synoptic_grid.fits";
const BASE: &str = "https://nispdata.nso.edu/ftp/kpvt/synoptic/mag/";
const MAP_COLS: usize = 360;
const MAP_ROWS: usize = 180;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn load_lsk(path: Option<&str>) -> Option<LeapSeconds> {
    match path {
        Some(p) => {
            let text = std::fs::read_to_string(p).ok()?;
            omegaflow::lsk::parse(&text)
        }
        None => omegaflow::archivar::embedded_lsk(),
    }
}

fn cr_from_path(path: &str) -> Option<i64> {
    let name = path.rsplit('/').next()?;
    let rest = name.strip_prefix('m')?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = has_flag(&args, "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            let path = compiled(NETLOC, DEFAULT_OUT);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            path.to_string_lossy().into_owned()
        }
    };
    let epoch = match arg_value(&args, "--epoch") {
        Some(v) => match parse_epoch(&v) {
            Some(e) => Some(e),
            None => {
                eprintln!("--epoch {v}: not a date (YYYY-MM-DD[THH:MM:SS])");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let Some(lsk) = load_lsk(arg_value(&args, "--lsk").as_deref()) else {
        eprintln!(
            "leap-second kernel unread — pass --lsk naif0012.tls or let the embedded copy parse"
        );
        std::process::exit(1);
    };
    let input = arg_value(&args, "--input");
    let url = arg_value(&args, "--url");
    let cr_arg = arg_value(&args, "--cr");
    let (bytes, source) = if let Some(path) = input {
        match std::fs::read(&path) {
            Ok(b) => (b, path),
            Err(e) => {
                eprintln!("read {path} returned void: {e}");
                std::process::exit(1);
            }
        }
    } else if let Some(url) = url {
        match fetch_raw_bytes(&url) {
            Some(b) => (b, url),
            None => {
                eprintln!("{url}: fetch void — no map, nothing written");
                std::process::exit(1);
            }
        }
    } else if let Some(cr) = cr_arg {
        let url = format!("{BASE}m{cr}f.fits");
        match fetch_raw_bytes(&url) {
            Some(b) => (b, url),
            None => {
                eprintln!("{url}: fetch void — no map, nothing written");
                std::process::exit(1);
            }
        }
    } else {
        eprintln!("--input <m<CR>f.fits> | --url <url> | --cr <carrington> required");
        std::process::exit(2);
    };
    let scan = match parse_raw_with(&bytes, &lsk, epoch) {
        Ok(scan) => scan,
        Err(e) => {
            eprintln!("{source}: raw FITS reads void ({e})");
            std::process::exit(1);
        }
    };
    if scan.cols != MAP_COLS || scan.rows != MAP_ROWS {
        eprintln!(
            "{source}: {}x{}, expected the KPVT synoptic {MAP_COLS}x{MAP_ROWS}",
            scan.cols, scan.rows
        );
        std::process::exit(1);
    }
    if let Some(cr) = cr_from_path(&source) {
        eprintln!("{source}: CR {cr}, {} pixels kept", scan.records.len());
    }
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    if std::fs::write(&out, &bytes).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    eprintln!(
        "{out}: raw FITS kept ({} B, sha256 {}), {} pixels, {} BLANK, {} unreadable",
        bytes.len(),
        sha256_hex(&bytes),
        scan.records.len(),
        scan.blanked,
        scan.non_finite
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cr_stem_is_only_a_label() {
        assert_eq!(cr_from_path("/tmp/m1625f.fits"), Some(1625));
        assert_eq!(cr_from_path("https://x/m2007f.fits"), Some(2007));
        assert_eq!(cr_from_path("h1625f.fits"), None);
    }
}
