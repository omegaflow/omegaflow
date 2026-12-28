use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdf::{CdfFile, is_epoch_type, value_present};

const FIELDS: usize = 4;
const NETLOC: &str = "cdaweb.gsfc.nasa.gov";
const BASE_URL: &str = "https://cdaweb.gsfc.nasa.gov/pub/data/gps/roti15min_jpl/";
const COMPILER: &str = "tools/harvest/src/bin/cdaweb_roti_compiler.rs";
const ROTI_VAR: &str = "rotimed";
const LAT_VAR: &str = "lat";
const LON_VAR: &str = "lon";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn type_name(t: u32) -> &'static str {
    match t {
        1 => "CDF_INT1",
        2 => "CDF_INT2",
        4 => "CDF_INT4",
        8 => "CDF_INT8",
        11 => "CDF_UINT1",
        12 => "CDF_UINT2",
        14 => "CDF_UINT4",
        21 => "CDF_REAL4",
        22 => "CDF_REAL8",
        31 => "CDF_EPOCH",
        32 => "CDF_EPOCH16",
        33 => "CDF_TIME_TT2000",
        41 => "CDF_BYTE",
        44 => "CDF_FLOAT",
        45 => "CDF_DOUBLE",
        51 => "CDF_CHAR",
        52 => "CDF_UCHAR",
        _ => "unknown",
    }
}

fn probe(path: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    let file = match CdfFile::parse(&bytes) {
        Ok(f) => f,
        Err(note) => {
            eprintln!("{path}: {:?}", note);
            std::process::exit(1);
        }
    };
    eprintln!(
        "{}: CDF {}.{}.{} encoding {} majority {} {} zVariables {} attributes eof {}",
        path,
        file.version.0,
        file.version.1,
        file.version.2,
        file.encoding,
        file.majority,
        file.vars.len(),
        file.num_att,
        file.eof,
    );
    for var in &file.vars {
        eprintln!(
            "  var {} {} {} x{} dims {:?} vary {:?} record_vary {} max_rec {}",
            var.var_num,
            var.name,
            type_name(var.data_type),
            var.num_elements,
            var.dim_sizes,
            var.dim_vary,
            var.record_vary,
            var.max_rec,
        );
    }
}

fn epoch_var(file: &CdfFile) -> Option<&omegaflow::cdf::CdfVar> {
    file.var("Epoch")
        .or_else(|| file.vars.iter().find(|v| is_epoch_type(v.data_type)))
}

fn roti_var(file: &CdfFile) -> Option<&omegaflow::cdf::CdfVar> {
    file.var(ROTI_VAR)
}

fn axis(file: &CdfFile, bytes: &[u8], name: &str) -> Option<Vec<f64>> {
    let var = file.var(name)?;
    let records = file.var_records(bytes, var).ok()?;
    let mut out = Vec::new();
    for (_, values) in records {
        out.extend(values);
    }
    if out.is_empty() { None } else { Some(out) }
}

fn parse_records(file: &CdfFile, bytes: &[u8]) -> Option<Vec<[f64; FIELDS]>> {
    let epoch = epoch_var(file)?;
    let roti = roti_var(file)?;
    let lat = axis(file, bytes, LAT_VAR)?;
    let lon = axis(file, bytes, LON_VAR)?;
    let epoch_map = file.epoch_map(bytes, epoch).ok()?;
    let records = file.var_records(bytes, roti).ok()?;
    let mut out: Vec<[f64; FIELDS]> = Vec::new();
    for (rec, values) in records {
        let Some(&t) = epoch_map.get(&rec) else {
            continue;
        };
        if !value_present(t) {
            continue;
        }
        for (k, value) in values.iter().enumerate() {
            let (i, j) = (k / lon.len(), k % lon.len());
            let (Some(&la), Some(&lo)) = (lat.get(i), lon.get(j)) else {
                break;
            };
            if !value_present(*value) {
                continue;
            }
            out.push([la, lo, t, *value]);
        }
    }
    out.sort_by(|a, b| {
        a[2].total_cmp(&b[2])
            .then(a[0].total_cmp(&b[0]))
            .then(a[1].total_cmp(&b[1]))
    });
    Some(out)
}

fn list_cdf_urls(html: &str, base: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in html.split("href=\"").skip(1) {
        let Some(end) = part.find('"') else {
            continue;
        };
        let href = &part[..end];
        if href.to_ascii_lowercase().ends_with(".cdf") {
            out.push(format!("{base}{href}"));
        }
    }
    out.sort();
    out.dedup();
    out
}

fn cdf_day(url: &str) -> Option<String> {
    let name = url.rsplit('/').next()?;
    let stem = match name.strip_suffix(".cdf") {
        Some(s) => s,
        None => name,
    };
    for token in stem.split('_') {
        if token.len() == 8 && token.bytes().all(|b| b.is_ascii_digit()) {
            return Some(token.to_string());
        }
    }
    None
}

fn list_day_urls(base: &str, html: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = list_cdf_urls(html, base)
        .into_iter()
        .filter_map(|url| cdf_day(&url).map(|day| (day, url)))
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

fn emit_records(records: &[[f64; FIELDS]], out: &str, origin: Option<&str>, void: usize) {
    if records.is_empty() {
        eprintln!("no records — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let mut text = String::from("lat,lon,t_unix,roti_tecu_min\n");
    for r in records {
        text.push_str(&format!("{},{},{},{}\n", r[0], r[1], r[2], r[3]));
    }
    let bytes_out = text.as_bytes().to_vec();
    if let Some(parent) = std::path::Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(out, &bytes_out).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    let t_min = match records.first() {
        Some(r) => r[2],
        None => f64::NAN,
    };
    let t_max = match records.last() {
        Some(r) => r[2],
        None => f64::NAN,
    };
    let v_min = records.iter().map(|r| r[3]).fold(f64::INFINITY, f64::min);
    let v_max = records
        .iter()
        .map(|r| r[3])
        .fold(f64::NEG_INFINITY, f64::max);
    eprintln!(
        "{out}: {} records ({} files void), ROTI [{}, {}] TECU/min, t [{}, {}] unix",
        records.len(),
        void,
        v_min,
        v_max,
        t_min,
        t_max
    );
    eprintln!(
        "  records {} bytes, sha256 {}",
        bytes_out.len(),
        sha256_hex(&bytes_out)
    );
    match omegaflow::cdaweb_roti::parse_csv(&text) {
        Some(parsed) if parsed.len() == records.len() => {
            eprintln!("  raw CSV: {} records parse", parsed.len());
        }
        _ => {
            eprintln!("  raw CSV parse void — the CSV stays unverified");
            std::process::exit(1);
        }
    }
    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{NETLOC}/{out_name}");
    if let Some(src) = origin {
        println!("origin {src}");
    }
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(&bytes_out));
    println!("format cdaweb_roti");
    println!("ttl 86400");
    println!("cmap .");
    println!("lat lat");
    println!("lon lon");
    println!(
        "quantity cdaweb_roti_tecu_min cdaweb_roti_tecu_min inverse-square scale TECU/min 900 0.0 0.0"
    );
}

fn emit_urls(urls: &[String], out: &str, origin: Option<&str>) {
    let mut records: Vec<[f64; FIELDS]> = Vec::new();
    let mut void = 0usize;
    for (i, url) in urls.iter().enumerate() {
        let Some(bytes) = fetch_raw_bytes(url) else {
            void += 1;
            eprintln!("{url}: the file stays unfetched");
            continue;
        };
        let file = match CdfFile::parse(&bytes) {
            Ok(f) => f,
            Err(note) => {
                void += 1;
                eprintln!("{url}: {:?}", note);
                continue;
            }
        };
        match parse_records(&file, &bytes) {
            Some(mut part) => records.append(&mut part),
            None => {
                void += 1;
                eprintln!("{url}: {ROTI_VAR} or Epoch absent — the file carries no map");
            }
        }
        if (i + 1) % 40 == 0 || i + 1 == urls.len() {
            eprintln!(
                "{}/{} files measured, {} records",
                i + 1,
                urls.len(),
                records.len()
            );
        }
    }
    emit_records(&records, out, origin, void);
}

fn compile_dir(url: &str, out: &str) {
    let base = if url.ends_with('/') {
        url.to_string()
    } else {
        format!("{url}/")
    };
    let Some(html) = fetch_raw_bytes(&base) else {
        eprintln!("{base}: the listing stays unfetched");
        std::process::exit(1);
    };
    let html = String::from_utf8_lossy(&html);
    let urls = list_cdf_urls(&html, &base);
    eprintln!("{base}: {} cdf files listed", urls.len());
    if urls.is_empty() {
        eprintln!("{base}: no cdf href — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    emit_urls(&urls, out, Some(&base));
}

fn compile_day(day: &str, out: &str) {
    if day.len() != 8 || !day.bytes().all(|b| b.is_ascii_digit()) {
        eprintln!("{day}: no civil YYYYMMDD day — the bin stays unwritten");
        std::process::exit(2);
    }
    let year = &day[..4];
    let base = format!("{BASE_URL}{year}/");
    let Some(html) = fetch_raw_bytes(&base) else {
        eprintln!("{base}: the listing stays unfetched");
        std::process::exit(1);
    };
    let html = String::from_utf8_lossy(&html);
    let days = list_day_urls(&base, &html);
    let Some((_, url)) = days.iter().find(|(d, _)| d == day) else {
        eprintln!("{day}: no source cdf in {base} — the CDF stays unwritten (0 honored)");
        std::process::exit(1);
    };
    compile_url(url, out);
}

fn list_days(year: &str) {
    let base = format!("{BASE_URL}{year}/");
    let Some(html) = fetch_raw_bytes(&base) else {
        eprintln!("{base}: the listing stays unfetched");
        std::process::exit(1);
    };
    let html = String::from_utf8_lossy(&html);
    for (day, _) in list_day_urls(&base, &html) {
        println!("{day}");
    }
}

fn compile_url(url: &str, out: &str) {
    let Some(bytes) = fetch_raw_bytes(url) else {
        eprintln!("{url}: fetch void — the raw CDF stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let Some(records) = omegaflow::cdaweb_roti::parse_cdf(&bytes) else {
        eprintln!("{url}: {ROTI_VAR} or Epoch absent — the raw CDF stays unwritten (0 honored)");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(out, &bytes).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    eprintln!(
        "{out}: {} records, raw CDF {} B",
        records.len(),
        bytes.len()
    );
}

fn compile_file(path: &str, out: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    let Some(records) = omegaflow::cdaweb_roti::parse_cdf(&bytes) else {
        eprintln!("{path}: {ROTI_VAR} or Epoch absent — the raw CDF stays unwritten (0 honored)");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(out, &bytes).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    eprintln!(
        "{out}: {} records, raw CDF {} B",
        records.len(),
        bytes.len()
    );
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(path) = arg_value(&args, "--probe") {
        probe(&path);
        return;
    }
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => match arg_value(&args, "--day") {
            Some(day) => format!("cdaweb_roti_{day}.cdf"),
            None => "cdaweb_roti.csv".to_string(),
        },
    };
    if args.iter().any(|a| a == "--list-days") {
        let Some(year) = arg_value(&args, "--year") else {
            eprintln!("usage: cdaweb_roti_compiler --list-days --year <YYYY>");
            std::process::exit(2);
        };
        list_days(&year);
        return;
    }
    if let Some(day) = arg_value(&args, "--day") {
        compile_day(&day, &out);
    } else if let Some(y) = arg_value(&args, "--year") {
        let url = format!("{BASE_URL}{y}/");
        compile_dir(&url, &out);
    } else if let Some(url) = arg_value(&args, "--dir") {
        compile_dir(&url, &out);
    } else if let Some(url) = arg_value(&args, "--url") {
        compile_url(&url, &out);
    } else if let Some(path) = arg_value(&args, "--file") {
        compile_file(&path, &out);
    } else {
        eprintln!(
            "usage: cdaweb_roti_compiler --probe <cdf> | --list-days --year <YYYY> | --day <YYYYMMDD> | --year <YYYY> | --dir <url> | --url <cdf> | --file <cdf> [--out <bin>] [--ci-mode]"
        );
        std::process::exit(2);
    }
    if ci_mode && !omegaflow::cdn::keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_file() -> CdfFile {
        CdfFile {
            version: (3, 0, 0),
            encoding: 1,
            little_endian: false,
            majority: 2,
            vars: Vec::new(),
            num_att: 0,
            eof: 0,
        }
    }

    #[test]
    fn an_absent_roti_variable_is_none() {
        let file = empty_file();
        assert!(roti_var(&file).is_none());
        assert!(epoch_var(&file).is_none());
        assert!(axis(&file, &[], LAT_VAR).is_none());
        assert!(parse_records(&file, &[]).is_none());
    }

    #[test]
    fn raw_csv_preserves_records() {
        let text = "-90,-180,1354416000,1.5\n87.5,175,1354416900,0\n";
        let parsed = omegaflow::cdaweb_roti::parse_csv(text).expect("raw CSV parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].lat, -90.0);
        assert_eq!(parsed[0].roti_tecu_min, 1.5);
    }

    #[test]
    fn cdf_reader_rejects_foreign_bytes() {
        assert!(omegaflow::cdaweb_roti::parse_cdf(b"XXXX").is_none());
    }

    #[test]
    fn cdf_fill_is_absent_and_zero_is_a_measurement() {
        assert!(!value_present(omegaflow::cdf::FILL_F64));
        assert!(value_present(0.0));
    }

    #[test]
    fn listing_extracts_only_cdf_hrefs() {
        let html = r#"<a href="gps_roti15min_jpl_20121201_v01.cdf">a</a>
            <a href="SHA1SUM">b</a>
            <a href="gps_roti15min_jpl_20121202_v01.cdf">c</a>"#;
        let urls = list_cdf_urls(
            html,
            "https://cdaweb.gsfc.nasa.gov/pub/data/gps/roti15min_jpl/2012/",
        );
        assert_eq!(urls.len(), 2);
        assert!(urls[0].ends_with("20121201_v01.cdf"));
        assert!(urls[1].ends_with("20121202_v01.cdf"));
    }

    #[test]
    fn cdf_day_reads_the_civil_stamp() {
        assert_eq!(
            cdf_day("https://x/gps_roti15min_jpl_20121201_v01.cdf").as_deref(),
            Some("20121201")
        );
        assert_eq!(cdf_day("https://x/SHA1SUM"), None);
        assert_eq!(cdf_day("https://x/gps_roti15min_jpl_v01.cdf"), None);
    }

    #[test]
    fn day_listing_groups_by_civil_day() {
        let html = r#"<a href="gps_roti15min_jpl_20121201_v01.cdf">a</a>
            <a href="gps_roti15min_jpl_20121202_v01.cdf">b</a>
            <a href="SHA1SUM">c</a>"#;
        let days = list_day_urls("https://x/2012/", html);
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].0, "20121201");
        assert!(days[0].1.ends_with("20121201_v01.cdf"));
        assert_eq!(days[1].0, "20121202");
    }
}
