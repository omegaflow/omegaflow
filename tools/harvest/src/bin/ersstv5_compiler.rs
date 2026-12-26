use omegaflow::archivar::geo::parse_ersstv5_csv;
use omegaflow::archivar::{embedded_lsk, fetch_raw_bytes};
use omegaflow::cdn::keep_local;

const NETLOC: &str = "coastwatch.pfeg.noaa.gov";
const BASE: &str = "https://coastwatch.pfeg.noaa.gov/erddap/griddap";
const DATASET: &str = "nceiErsstv5";
const DEFAULT_OUT: &str = "ersstv5_nino34.csv";
const TIME_START: &str = "1854-01-01T00:00:00Z";
const TIME_STOP: &str = "2026-08-01T00:00:00Z";
const LAT_MIN: f64 = -5.0;
const LAT_MAX: f64 = 5.0;
const LON_MIN: f64 = 190.0;
const LON_MAX: f64 = 240.0;

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_f64(args: &[String], name: &str, fallback: f64) -> Result<f64, String> {
    match arg_value(args, name) {
        Some(v) => v
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("{name} {v} carries no finite degree value")),
        None => Ok(fallback),
    }
}

fn grid_url(
    time_start: &str,
    time_stop: &str,
    lat_min: f64,
    lat_max: f64,
    lon_min: f64,
    lon_max: f64,
) -> String {
    format!(
        "{BASE}/{DATASET}.csv?ssta[({time_start}):1:({time_stop})][(0.0):1:(0.0)][({lat_min}):1:({lat_max})][({lon_min}):1:({lon_max})]"
    )
}

fn run(args: &[String]) -> Result<(), String> {
    let lsk = embedded_lsk().ok_or_else(|| {
        "the embedded naif0012.tls stays unread — the date→TDB step is unavailable".to_string()
    })?;
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(args, "--out") {
        Some(v) => v,
        None => DEFAULT_OUT.to_string(),
    };
    let time_start = match arg_value(args, "--time-start") {
        Some(v) => v,
        None => TIME_START.to_string(),
    };
    let time_stop = match arg_value(args, "--time-stop") {
        Some(v) => v,
        None => TIME_STOP.to_string(),
    };
    let lat_min = parse_f64(args, "--lat-min", LAT_MIN)?;
    let lat_max = parse_f64(args, "--lat-max", LAT_MAX)?;
    let lon_min = parse_f64(args, "--lon-min", LON_MIN)?;
    let lon_max = parse_f64(args, "--lon-max", LON_MAX)?;
    if !(lat_min < lat_max) || !(lon_min < lon_max) {
        return Err("the bounding box carries no positive extent".to_string());
    }

    let url = grid_url(&time_start, &time_stop, lat_min, lat_max, lon_min, lon_max);
    let bytes = fetch_raw_bytes(&url).ok_or_else(|| format!("{url}: fetch void"))?;
    let text = String::from_utf8_lossy(&bytes);
    let records = parse_ersstv5_csv(&text, &lsk);
    if records.is_empty() {
        return Err(format!(
            "{url}: no measured ssta cell left the harvest ({} B) — the CSV stays unwritten (0 honored)",
            bytes.len()
        ));
    }

    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out, &bytes).map_err(|e| format!("write {out} returned void: {e}"))?;
    let reparsed = std::fs::read(&out)
        .map(|b| parse_ersstv5_csv(&String::from_utf8_lossy(&b), &lsk).len())
        .map_err(|e| format!("read {out} returned void: {e}"))?;
    if reparsed != records.len() {
        return Err(format!(
            "{out}: {} parsed vs {} measured — the asset stays unverified",
            reparsed,
            records.len()
        ));
    }
    eprintln!(
        "{out}: {} Niño3.4 ssta cells ({url}, box {lat_min}..{lat_max} lat / {lon_min}..{lon_max} lon), raw CSV verified ({} B)",
        records.len(),
        bytes.len()
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        return Err(format!("{out}: CDN upload did not reach the release"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("ersstv5_compiler: {msg}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omegaflow::archivar::geo::COMP_ERSSTV5;
    use omegaflow::lsk::{LeapSeconds, days_from_civil};

    #[test]
    fn grid_url_names_the_measured_nino34_csv() {
        let url = grid_url(TIME_START, TIME_STOP, LAT_MIN, LAT_MAX, LON_MIN, LON_MAX);
        assert!(
            url.starts_with("https://coastwatch.pfeg.noaa.gov/erddap/griddap/nceiErsstv5.csv?ssta")
        );
        assert!(url.contains("[(1854-01-01T00:00:00Z):1:(2026-08-01T00:00:00Z)]"));
        assert!(url.contains("[(-5):1:(5)]"));
        assert!(url.contains("[(190):1:(240)]"));
    }

    #[test]
    fn raw_csv_parse_converts_civil_times_to_tdb() {
        let lsk = LeapSeconds {
            delta_t_a: 32.184,
            deltas: vec![(0.0, -1e12), (37.0, 1483228800.0)],
        };
        let csv = "time,latitude,longitude,ssta\r\n\
UTC,degrees,degrees,degrees_C\r\n\
2020-01-01T00:00:00Z,0.0,190.0,0.75\r\n\
2020-02-01T00:00:00Z,0.0,240.0,-1.5\r\n";
        let recs = parse_ersstv5_csv(csv, &lsk);
        assert_eq!(recs.len(), 2);
        let days = days_from_civil(2020, 1, 1).unwrap() as f64;
        let expect = days * 86400.0 + 32.184 + 37.0 - 946_728_000.0;
        assert!((recs[0].t - expect).abs() < 1e-9);
        assert_eq!(recs[0].lat, 0.0);
        assert_eq!(recs[0].lon, 190.0);
        assert_eq!(recs[0].val, 0.75);
        assert_eq!(recs[0].comp, COMP_ERSSTV5);
        assert_eq!(recs[1].val, -1.5);
    }
}
