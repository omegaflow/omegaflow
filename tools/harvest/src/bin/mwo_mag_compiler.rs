use omegaflow::archivar::asset_path::compiled;
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::mwo_mag::{Kind, parse_epoch, parse_raw_with};
use omegaflow::cdn::keep_local;
use omegaflow::lsk::LeapSeconds;
use omegaflow::sha256::sha256_hex;

const NETLOC: &str = "sha.stanford.edu";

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

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = has_flag(&args, "--ci-mode");
    let Some(kind) = arg_value(&args, "--kind").as_deref().and_then(Kind::parse) else {
        eprintln!("--kind mp|dp required (mp = magnetogram GAUSS, dp = dopplergram KM/SEC)");
        std::process::exit(2);
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            let name = match kind {
                Kind::Mp => "mwo_mag_mp.fits",
                Kind::Dp => "mwo_mag_dp.fits",
            };
            let path = compiled(NETLOC, name);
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
    let (bytes, source) = if let Some(path) = arg_value(&args, "--input") {
        match std::fs::read(&path) {
            Ok(b) => (b, path),
            Err(e) => {
                eprintln!("read {path} returned void: {e}");
                std::process::exit(1);
            }
        }
    } else if let Some(url) = arg_value(&args, "--url") {
        match fetch_raw_bytes(&url) {
            Some(b) => (b, url),
            None => {
                eprintln!("{url}: fetch void — no frame, nothing written");
                std::process::exit(1);
            }
        }
    } else {
        eprintln!("--input <MP/DP .fits> | --url <url> required");
        std::process::exit(2);
    };
    let cenlon_override = arg_value(&args, "--cenlon").and_then(|v| v.parse::<f64>().ok());
    let scan = match parse_raw_with(&bytes, kind, &lsk, epoch, cenlon_override) {
        Ok(scan) => scan,
        Err(e) => {
            eprintln!("{source}: raw FITS reads void ({e})");
            std::process::exit(1);
        }
    };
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
        "{out}: raw FITS kept ({} B, {:?} x {:?}, sha256 {}), {} disk pixels, {} BLANK, {} off-disk, {} unreadable{}",
        bytes.len(),
        scan.cols,
        scan.rows,
        sha256_hex(&bytes),
        scan.records.len(),
        scan.blanked,
        scan.outside,
        scan.unreadable,
        if scan.bunit_absent {
            ", BUNIT absent"
        } else {
            ""
        }
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}
