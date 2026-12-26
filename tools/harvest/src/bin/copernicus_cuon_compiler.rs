use omegaflow::archivar::copernicus::{parse_cdm_obs, retrieve};
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::geo::{GeoRec, parse_geo_records_tsv, write_geo_records_tsv};
use omegaflow::cdn::keep_local;
use omegaflow::hdf5::{Hdf5Attribute, Hdf5File};
use omegaflow::lsk::LeapSeconds;
use omegaflow::lsk::parse as parse_lsk;
use omegaflow::spectral::SPECTRAL_NO_BAND;

const DATASET: &str = "insitu-comprehensive-upper-air-observation-network";
const NETLOC: &str = "cds.climate.copernicus.eu";
const EXTRA_INPUTS: &str = "\"version\":\"1_1_0\",";
const VARIABLES: &[&str] = &[
    "air_dewpoint",
    "air_temperature",
    "dew_point_depression",
    "eastward_wind_speed",
    "geopotential_height",
    "northward_wind_speed",
    "relative_humidity",
    "specific_humidity",
    "wind_from_direction",
    "wind_speed",
];

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_secret(text: &str, key: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key && !v.trim().is_empty() {
                found = Some(v.trim().to_string());
            }
        }
    }
    found
}

fn secret(name: &str) -> Option<String> {
    if let Ok(v) = std::env::var(name) {
        if !v.is_empty() {
            return Some(v);
        }
    }
    let body = std::fs::read_to_string(".secrets.local").ok()?;
    parse_secret(&body, name)
}

fn parse_area(text: &str) -> Option<[f64; 4]> {
    let parts: Vec<f64> = text
        .split(',')
        .filter_map(|p| p.trim().parse::<f64>().ok())
        .collect();
    match parts.as_slice() {
        [north, west, south, east] => Some([*north, *west, *south, *east]),
        _ => None,
    }
}

fn build_inputs(year: &str, month: Option<&str>, day: Option<&str>, area: [f64; 4]) -> String {
    let vars = VARIABLES
        .iter()
        .map(|v| format!("\"{v}\""))
        .collect::<Vec<_>>()
        .join(",");
    let mut body = format!("{{\"inputs\":{{{EXTRA_INPUTS}\"year\":[\"{year}\"],");
    if let Some(m) = month {
        body.push_str(&format!("\"month\":[\"{m}\"],"));
    }
    if let Some(d) = day {
        body.push_str(&format!("\"day\":[\"{d}\"],"));
    }
    body.push_str(&format!(
        "\"area\":[{},{},{},{}],\"variable\":[{vars}],\"data_format\":\"csv\"}}}}",
        area[0], area[1], area[2], area[3]
    ));
    body
}

fn attr_text(a: &Hdf5Attribute) -> Option<String> {
    if a.datatype.class != 3 {
        return None;
    }
    let end = a.data.iter().position(|&b| b == 0).unwrap_or(a.data.len());
    let t = String::from_utf8_lossy(&a.data[..end]).trim().to_string();
    (!t.is_empty()).then_some(t)
}

fn read_f64_range(file: &Hdf5File<'_>, name: &str) -> Option<Vec<f64>> {
    file.read_f64_dataset(name).ok().or_else(|| {
        file.read_f32_dataset(name)
            .ok()
            .map(|v| v.into_iter().map(|x| x as f64).collect())
    })
}

fn parse_cuon_netcdf(bytes: &[u8], lsk: &LeapSeconds) -> Vec<GeoRec> {
    let Ok(file) = Hdf5File::parse(bytes) else {
        return Vec::new();
    };
    let Some(time) = read_f64_range(&file, "time") else {
        return Vec::new();
    };
    let Some(lat) = read_f64_range(&file, "latitude") else {
        return Vec::new();
    };
    let Some(lon) = read_f64_range(&file, "longitude") else {
        return Vec::new();
    };
    let Some(plev) = read_f64_range(&file, "plev") else {
        return Vec::new();
    };
    let Some(temp) = read_f64_range(&file, "temperature") else {
        return Vec::new();
    };
    let Some(q) = read_f64_range(&file, "specific_humidity") else {
        return Vec::new();
    };
    let Some(gh) = read_f64_range(&file, "geopotential_height") else {
        return Vec::new();
    };
    let Some(units) = file.attribute("time", "units").and_then(attr_text) else {
        return Vec::new();
    };
    let Some(rest) = units.strip_prefix("days since ") else {
        return Vec::new();
    };
    let mut it = rest.splitn(3, '-');
    let y = it.next().and_then(|v| v.parse::<i64>().ok());
    let m = it.next().and_then(|v| v.parse::<i64>().ok());
    let d = it
        .next()
        .and_then(|v| v.trim().get(0..2))
        .and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (y, m, d) else {
        return Vec::new();
    };
    let Some(days) = omegaflow::lsk::days_from_civil(y, m, d) else {
        return Vec::new();
    };
    let base = days as f64 * 86400.0;
    let nt = time.len();
    let nl = lon.len();
    let na = lat.len();
    let np = plev.len();
    if nt == 0 || nl == 0 || na == 0 || np == 0 {
        return Vec::new();
    }
    let total = nt.saturating_mul(nl).saturating_mul(na).saturating_mul(np);
    if temp.len() < total || q.len() < total {
        return Vec::new();
    }
    let comp_t = omegaflow::archivar::copernicus::comp_of("air_temperature");
    let comp_q = omegaflow::archivar::copernicus::comp_of("specific_humidity");
    let comp_g = omegaflow::archivar::copernicus::comp_of("geopotential_height");
    let mut out = Vec::new();
    for ti in 0..nt {
        let Some(t) = lsk.unix_to_tdb(base + time[ti] * 86400.0) else {
            continue;
        };
        for li in 0..nl {
            for ai in 0..na {
                for pi in 0..np {
                    let idx = ((ti * nl + li) * na + ai) * np + pi;
                    let Some(&alt) = gh.get(idx) else {
                        continue;
                    };
                    if !alt.is_finite() || alt.abs() >= 1e30 {
                        continue;
                    }
                    let mut push = |comp: Option<u32>, val: f64| {
                        if let Some(comp) = comp {
                            if val.is_finite() && val.abs() < 1e30 {
                                out.push(GeoRec {
                                    t,
                                    lat: lat[ai],
                                    lon: lon[li],
                                    alt,
                                    freq: SPECTRAL_NO_BAND,
                                    bin_width: SPECTRAL_NO_BAND,
                                    val,
                                    comp,
                                    station: 0,
                                });
                            }
                        }
                    };
                    push(comp_t, temp[idx]);
                    push(comp_q, q[idx]);
                    push(comp_g, alt);
                }
            }
        }
    }
    out
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let source = arg_value(&args, "--source");
    let year = match arg_value(&args, "--year") {
        Some(v) => v,
        None if source.is_some() => String::new(),
        None => {
            eprintln!("--year (e.g. 2020) required unless --source is given");
            std::process::exit(1);
        }
    };
    let month = arg_value(&args, "--month");
    let day = arg_value(&args, "--day");
    let area = match arg_value(&args, "--area").as_deref().map(parse_area) {
        Some(Some(a)) => a,
        None => [90.0, -180.0, -90.0, 180.0],
        Some(None) => {
            eprintln!("--area reads void — the order is north,west,south,east");
            std::process::exit(1);
        }
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            eprintln!("--out <path> required");
            std::process::exit(1);
        }
    };
    let lsk = match arg_value(&args, "--lsk")
        .and_then(|p| omegaflow::archivar::fetch::read_text_url_or_file(&p))
        .and_then(|t| parse_lsk(&t))
    {
        Some(l) => l,
        None => {
            eprintln!("--lsk absent — the TDB conversion stays void");
            std::process::exit(1);
        }
    };
    let records = if let Some(source) = source.as_deref() {
        let bytes = if source.starts_with("http://") || source.starts_with("https://") {
            match fetch_raw_bytes(source) {
                Some(b) => b,
                None => {
                    eprintln!("{source}: fetch void — the bin stays unwritten");
                    std::process::exit(1);
                }
            }
        } else {
            match std::fs::read(source) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("read {source}: {e}");
                    std::process::exit(1);
                }
            }
        };
        parse_cuon_netcdf(&bytes, &lsk)
    } else {
        let token = match secret("CDS_API_KEY") {
            Some(t) => t,
            None => {
                eprintln!("CDS_API_KEY absent (.secrets.local) — the TSV stays unwritten");
                std::process::exit(1);
            }
        };
        let inputs = build_inputs(&year, month.as_deref(), day.as_deref(), area);
        let csv = match retrieve(DATASET, &inputs, &token) {
            Some(b) => b,
            None => {
                eprintln!("{DATASET}: retrieval void — the TSV stays unwritten");
                std::process::exit(1);
            }
        };
        let text = String::from_utf8_lossy(&csv);
        parse_cdm_obs(&text, &lsk)
    };
    if records.is_empty() {
        eprintln!("{DATASET}: no measured records — the TSV stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let Some(text) = write_geo_records_tsv(&records) else {
        eprintln!("{DATASET}: a record is not finite — the TSV stays unwritten");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &text).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    match parse_geo_records_tsv(&text) {
        Some(parsed) if parsed.len() == records.len() => eprintln!(
            "{DATASET}: {} geo records written, roundtrip parses",
            parsed.len()
        ),
        _ => {
            eprintln!("{out}: roundtrip parse void — the TSV stays unverified");
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}
