use omegaflow::archivar::copernicus::{parse_cdm_obs, retrieve};
use omegaflow::archivar::geo::{MAGIC_CDM, parse_bin, write_bin};
use omegaflow::cdn::keep_local;
use omegaflow::lsk::parse as parse_lsk;

const DATASET: &str = "insitu-observations-near-surface-temperature-us-climate-reference-network";
const NETLOC: &str = "cds.climate.copernicus.eu";
const EXTRA_INPUTS: &str = "\"time_aggregation\":\"daily\",";
const VARIABLES: &[&str] = &[
    "accumulated_precipitation",
    "air_temperature",
    "daily_global_solar_radiation",
    "daily_maximum_air_temperature",
    "daily_maximum_relative_humidity",
    "daily_mean_air_temperature",
    "daily_minimum_air_temperature",
    "daily_minimum_relative_humidity",
    "maximum_soil_temperature",
    "maximum_solar_irradiance",
    "minimum_soil_temperature",
    "minimum_solar_irradiance",
    "monthly_global_solar_radiation",
    "relative_humidity",
    "soil_moisture_100cm_from_earth_surface",
    "soil_moisture_10cm_from_earth_surface",
    "soil_moisture_20cm_from_earth_surface",
    "soil_moisture_50cm_from_earth_surface",
    "soil_moisture_5cm_from_earth_surface",
    "soil_temperature",
    "soil_temperature_100cm_from_earth_surface",
    "soil_temperature_10cm_from_earth_surface",
    "soil_temperature_20cm_from_earth_surface",
    "soil_temperature_50cm_from_earth_surface",
    "soil_temperature_5cm_from_earth_surface",
    "solar_irradiance",
    "wetness",
    "wind_speed_2_meters_from_earth_surface",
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

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let year = match arg_value(&args, "--year") {
        Some(v) => v,
        None => {
            eprintln!("--year (e.g. 2020) required");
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
    let token = match secret("CDS_API_KEY") {
        Some(t) => t,
        None => {
            eprintln!("CDS_API_KEY absent (.secrets.local) — the bin stays unwritten");
            std::process::exit(1);
        }
    };
    let inputs = build_inputs(&year, month.as_deref(), day.as_deref(), area);
    let csv = match retrieve(DATASET, &inputs, &token) {
        Some(b) => b,
        None => {
            eprintln!("{DATASET}: retrieval void — the bin stays unwritten");
            std::process::exit(1);
        }
    };
    let text = String::from_utf8_lossy(&csv);
    let records = parse_cdm_obs(&text, &lsk);
    if records.is_empty() {
        eprintln!("{DATASET}: no measured records — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let bytes = write_bin(MAGIC_CDM, &records);
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &bytes).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    match parse_bin(MAGIC_CDM, &bytes) {
        Some(parsed) => eprintln!(
            "{DATASET}: {} geo records written, roundtrip parses",
            parsed.len()
        ),
        None => {
            eprintln!("{out}: roundtrip parse void — the bin stays unverified");
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}
