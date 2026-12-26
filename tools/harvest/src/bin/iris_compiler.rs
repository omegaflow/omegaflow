use omegaflow::archivar::embedded_lsk;
use omegaflow::archivar::iris;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;
use omegaflow::fits::{FitsHeader, FitsImage, FitsTable};
use omegaflow::lsk::days_from_civil;

const NETLOC: &str = "vso.stanford.edu";
const FORMAT: &str = "iris";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn iso_unix(s: &str) -> Option<f64> {
    let t = s.trim();
    let (date, time) = t.split_once('T')?;
    let mut dparts = date.split('-');
    let year: i64 = dparts.next()?.parse().ok()?;
    let month: i64 = dparts.next()?.parse().ok()?;
    let day: i64 = dparts.next()?.parse().ok()?;
    let time = time.strip_suffix('Z').unwrap_or(time);
    let mut tparts = time.split(':');
    let hour: f64 = tparts.next()?.parse().ok()?;
    let minute: f64 = tparts.next()?.parse().ok()?;
    let sec: f64 = tparts.next().unwrap_or("0").parse().ok()?;
    let days = days_from_civil(year, month, day)?;
    Some(days as f64 * 86400.0 + hour * 3600.0 + minute * 60.0 + sec)
}

fn header_time(hdr: &FitsHeader) -> Option<f64> {
    for key in ["T_OBS", "DATE_OBS", "DATE-OBS"] {
        if let Some(s) = hdr.str_unescaped(key) {
            if let Some(unix) = iso_unix(&s) {
                return Some(unix);
            }
        }
    }
    None
}

fn find_image(bytes: &[u8]) -> Option<(FitsImage, FitsHeader)> {
    let mut off = 0usize;
    while off + 80 <= bytes.len() {
        let (hdr, _) = FitsHeader::parse(bytes, off)?;
        if hdr.value("XTENSION") == Some("'BINTABLE'") {
            let (_, next) = FitsTable::parse(bytes, off)?;
            off = next;
            continue;
        }
        let (img, next) = FitsImage::parse(bytes, off)?;
        if img.dims[0] > 0 && img.dims[1] > 0 {
            return Some((img, hdr));
        }
        off = next;
    }
    None
}

fn count_finite_pixels(img: &FitsImage, buf: &[u8]) -> usize {
    let mut n = 0usize;
    for z in 0..img.dims[2] {
        for y in 0..img.dims[1] {
            for x in 0..img.dims[0] {
                if let Some(v) = img.value_f64(buf, [x, y, z])
                    && v.is_finite()
                {
                    n += 1;
                }
            }
        }
    }
    n
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let input = arg_value(args, "--input")
        .ok_or_else(|| "--input <fits> absent — the file stays unread".to_string())?;
    let out = match arg_value(args, "--out") {
        Some(p) if !p.is_empty() => p,
        _ => format!("data/{NETLOC}/{FORMAT}.fits"),
    };

    let bytes = omegaflow::archivar::fetch::read_bytes_source(&input)
        .map_err(|e| format!("{input}: read void ({e})"))?;
    let (img, img_hdr) = find_image(&bytes)
        .ok_or_else(|| format!("{input}: carries no readable image array — refused"))?;
    let primary = FitsHeader::parse(&bytes, 0).map(|(h, _)| h);
    let unix = primary
        .as_ref()
        .and_then(header_time)
        .or_else(|| header_time(&img_hdr))
        .ok_or_else(|| {
            format!(
                "{input}: no T_OBS/DATE_OBS reads — the observation time stays unnamed, refused"
            )
        })?;
    let lsk = embedded_lsk()
        .ok_or_else(|| "the embedded naif0012.tls stays unread — no TDB clock".to_string())?;
    let t = lsk
        .unix_to_tdb(unix)
        .ok_or_else(|| format!("{input}: the observation time stays untranslated to TDB"))?;

    let _ = t;
    let samples = count_finite_pixels(&img, &bytes);
    if samples == 0 {
        return Err(format!(
            "{input}: no finite pixel left the array — the raw FITS stays unwritten (0 honored)"
        ));
    }
    let Some(parsed) = iris::parse_series(&bytes) else {
        return Err("the raw FITS does not read back — the raw FITS stays unwritten".to_string());
    };
    if parsed.len() != samples {
        return Err("the raw FITS sample count differs — the raw FITS stays unwritten".to_string());
    }
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {} void: {e}", parent.display()))?;
        }
    }
    std::fs::write(&out, &bytes).map_err(|e| format!("write {out} void: {e}"))?;

    println!("url local/{NETLOC}/{FORMAT}.fits");
    println!("origin {input}");
    println!("compiler tools/harvest/src/bin/iris_compiler.rs");
    println!("format {FORMAT}");
    println!("sha256 {}", sha256_hex(&bytes));
    eprintln!(
        "{out}: {} samples, {} B, raw parse holds",
        parsed.len(),
        bytes.len()
    );

    if ci_mode && !keep_local(NETLOC, &out) {
        return Err(format!("{out}: the CDN upload returned void"));
    }
    Ok(())
}

fn selftest() {
    if iris::parse_series(b"XXXX").is_some() {
        eprintln!("selftest: foreign bytes read back");
        std::process::exit(1);
    }
    eprintln!("iris_compiler: selftest passes (raw FITS reader)");
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--selftest") {
        selftest();
        return;
    }
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!(
            "usage: iris_compiler --input <iris_level2.fits> [--out <file.fits>] [--ci-mode] | --selftest"
        );
        std::process::exit(2);
    }
    if let Err(msg) = run(&args) {
        eprintln!("iris_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_asset_is_void() {
        assert!(iris::parse_series(b"XXXX").is_none());
    }
}
