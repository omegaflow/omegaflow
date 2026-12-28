use omegaflow::archivar::cdn;
use omegaflow::archivar::embedded_lsk;
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::superdarn_rawacf::{
    decompress_if_needed, fetch_hdw, hdw_site, parse_blocks, parse_raw_with,
};
use omegaflow::cdn::keep_local;
use std::fs;

const NETLOC: &str = "frdr-dfdr.ca";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn code_from_path(path: &str) -> Option<String> {
    let base = match path.rsplit('/').next() {
        Some(v) => v,
        None => path,
    };
    for part in base.split('.') {
        if part.len() == 3 && part.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Some(part.to_ascii_lowercase());
        }
    }
    None
}

fn date_from_path(path: &str) -> Option<String> {
    let base = match path.rsplit('/').next() {
        Some(v) => v,
        None => path,
    };
    let first = base.split('.').next()?;
    if first.len() == 8 && first.bytes().all(|b| b.is_ascii_digit()) {
        Some(first.to_string())
    } else {
        None
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: superdarn_rawacf_compiler --input <file.rawacf[.bz2]> | --url <url> --out <superdarn_rawacf.rawacf.bz2> [--radar <code>] [--date <YYYYMMDD>] --body <name> [--ci-mode]";
    let out_path = match arg_value(&args, "--out").or_else(|| arg_value(&args, "--out-bin")) {
        Some(v) => v,
        None => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    };
    if std::path::Path::new(&out_path)
        .extension()
        .is_some_and(|e| e == "bin")
    {
        eprintln!("{out_path}: a .bin derivative is refused; write the raw .rawacf.bz2");
        std::process::exit(1);
    }
    let source = match arg_value(&args, "--input").or_else(|| arg_value(&args, "--url")) {
        Some(v) => v,
        None => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    };
    let radar = match arg_value(&args, "--radar").or_else(|| code_from_path(&source)) {
        Some(v) => v,
        None => {
            eprintln!(
                "superdarn rawacf: {} carries no radar code — --radar <code> stays required",
                source
            );
            std::process::exit(1);
        }
    };
    let date = arg_value(&args, "--date").or_else(|| date_from_path(&source));
    let receiver = match arg_value(&args, "--body") {
        Some(v) if !v.is_empty() => v,
        _ => {
            eprintln!(
                "superdarn rawacf: --body <name> is required — the receiver body is declared, never defaulted"
            );
            std::process::exit(1);
        }
    };
    let raw = if source.starts_with("http://") || source.starts_with("https://") {
        match fetch_raw_bytes(&source) {
            Some(b) => b,
            None => {
                eprintln!("superdarn rawacf: {} stayed unreadable — pending", source);
                std::process::exit(1);
            }
        }
    } else {
        match fs::read(&source) {
            Ok(b) => b,
            Err(_) => {
                eprintln!("superdarn rawacf: {} stayed unreadable — pending", source);
                std::process::exit(1);
            }
        }
    };
    let bytes = match decompress_if_needed(&raw) {
        Some(b) => b,
        None => {
            eprintln!(
                "superdarn rawacf: {} carries no DMap body — pending",
                source
            );
            std::process::exit(1);
        }
    };
    let blocks = parse_blocks(&bytes);
    if blocks.is_empty() {
        eprintln!(
            "superdarn rawacf: {} carries no DMap record — pending",
            source
        );
        std::process::exit(1);
    }
    eprintln!(
        "superdarn rawacf: {} DMap records, {} B from {}",
        blocks.len(),
        bytes.len(),
        source
    );
    let hdw = match fetch_hdw(&radar) {
        Some(b) => b,
        None => {
            eprintln!(
                "superdarn rawacf: hdw.dat.{} stayed unreadable — position stays absent",
                radar
            );
            std::process::exit(1);
        }
    };
    let hdw_text = String::from_utf8_lossy(&hdw).into_owned();
    let site = match hdw_site(&hdw_text, date.as_deref()) {
        Some(s) => s,
        None => {
            eprintln!(
                "superdarn rawacf: hdw.dat.{} carries no site geometry — position stays absent",
                radar
            );
            std::process::exit(1);
        }
    };
    eprintln!(
        "superdarn rawacf: {} site lat {:.4} lon {:.4} boresight {:.2}",
        radar, site.lat_deg, site.lon_deg, site.boresight_deg
    );
    let lsk = match embedded_lsk() {
        Some(l) => l,
        None => {
            eprintln!(
                "superdarn rawacf: the embedded naif0012 table parses void — TDB stays unread"
            );
            std::process::exit(1);
        }
    };
    let re_km = match cdn::body_mean_radius_km(&receiver) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("superdarn rawacf: {e}");
            std::process::exit(1);
        }
    };
    let Some(records) = parse_raw_with(&bytes, &site, &lsk, re_km) else {
        eprintln!("superdarn rawacf: no cell rows — the raw archive stays unwritten (0 honored)");
        std::process::exit(1);
    };
    if fs::write(&out_path, &raw).is_err() {
        eprintln!("write {} returned void", out_path);
        std::process::exit(1);
    }
    eprintln!(
        "{}: {} geo records read from raw DMap, {} raw bytes kept, sha256 {}",
        out_path,
        records.len(),
        raw.len(),
        sha256_hex(&raw)
    );
    println!("{} sha256 {}", out_path, sha256_hex(&raw));
    if args.iter().any(|a| a == "--ci-mode") && !keep_local(NETLOC, &out_path) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_carries_radar_and_date() {
        let path = "/x/20230101.0000.00.fir.a.rawacf.bz2";
        assert_eq!(code_from_path(path).as_deref(), Some("fir"));
        assert_eq!(date_from_path(path).as_deref(), Some("20230101"));
        assert_eq!(
            code_from_path("/x/20230101.0000.03.gbr.rawacf.bz2").as_deref(),
            Some("gbr")
        );
        assert_eq!(code_from_path("/x/plain").as_deref(), None);
    }
}
