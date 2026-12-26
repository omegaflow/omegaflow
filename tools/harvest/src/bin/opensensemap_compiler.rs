use omegaflow::archivar::embedded_lsk;
use omegaflow::archivar::fetch_raw;
use omegaflow::archivar::geo::parse_opensensemap_text;
use omegaflow::cdn::keep_local;
use omegaflow::sha256::sha256_hex;

const NETLOC: &str = "api.opensensemap.org";
const DEFAULT_URL: &str = "https://api.opensensemap.org/boxes/data?bbox=7.5,47.5,8.5,48.5&phenomenon=Temperatur&from=2026-12-20T00:00:00Z&to=2026-12-21T00:00:00Z&format=json";

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn run(args: &[String]) -> Result<(), String> {
    let lsk = embedded_lsk().ok_or_else(|| {
        "the embedded naif0012.tls stays unread — the date→TDB step is unavailable".to_string()
    })?;
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(args, "--out") {
        Some(v) => v,
        None => format!("data/{NETLOC}/opensensemap_temperatur.json"),
    };
    let url = match arg_value(args, "--url") {
        Some(v) => v,
        None => match arg_value(args, "--boxes-url") {
            Some(v) => v,
            None => DEFAULT_URL.to_string(),
        },
    };
    let body = match arg_value(args, "--file") {
        Some(path) => {
            std::fs::read_to_string(&path).map_err(|e| format!("{path}: read void ({e})"))?
        }
        None => fetch_raw(&url, None, &[]).ok_or_else(|| format!("{url}: fetch void"))?,
    };
    let records = parse_opensensemap_text(&body, &lsk)
        .ok_or_else(|| format!("{url}: no temperature measurement left the raw JSON (0 honored)"))?;
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    std::fs::write(&out, body.as_bytes()).map_err(|e| format!("write {out} returned void: {e}"))?;
    eprintln!(
        "{out}: {} temperature records from raw JSON ({} B, sha256 {}), raw stays the asset",
        records.len(),
        body.len(),
        sha256_hex(body.as_bytes())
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
        eprintln!("opensensemap_compiler: {msg}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omegaflow::archivar::LeapSeconds;

    fn test_lsk() -> LeapSeconds {
        LeapSeconds {
            delta_t_a: 32.184,
            deltas: vec![(37.0, 1_483_228_800.0)],
        }
    }

    #[test]
    fn raw_measurement_rows_keep_celsius_and_skip_other_units() {
        let lsk = test_lsk();
        let body = r#"[
            {"phenomenon":"Temperatur","unit":"°C","value":"16.20","lat":47.965607,"lon":7.854586,"createdAt":"2026-09-23T17:25:09.195Z"},
            {"phenomenon":"Temperatur","unit":"°F","value":"61.0","lat":47.0,"lon":7.0,"createdAt":"2026-09-23T17:25:09.195Z"},
            {"phenomenon":"Temperatur","unit":"°C","value":"-12.5","lat":47.0,"lon":7.0,"createdAt":"2026-09-23T17:25:09.195Z"}
        ]"#;
        let records = parse_opensensemap_text(body, &lsk).expect("raw JSON parses");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].val, -12.5);
        assert_eq!(records[1].val, 16.20);
        assert!((records[1].lat - 47.965607).abs() < 1e-9);
        assert!((records[1].lon - 7.854586).abs() < 1e-9);
        assert_eq!(records[0].comp, omegaflow::archivar::geo::COMP_OSM_TEMP);
    }

    #[test]
    fn raw_detail_object_reads_the_temperatur_sensor() {
        let lsk = test_lsk();
        let body = r#"[
            {"currentLocation":{"coordinates":[7.854586,47.965607]},"sensors":[
                {"title":"PM10","unit":"µg/m³","lastMeasurement":{"value":"3.17","createdAt":"2026-09-23T17:25:09.195Z"}},
                {"title":"Temperatur","unit":"°C","lastMeasurement":{"value":"16.20","createdAt":"2026-09-23T17:25:09.195Z"}}
            ]}
        ]"#;
        let records = parse_opensensemap_text(body, &lsk).expect("raw detail parses");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].val, 16.20);
        let expect =
            omegaflow::archivar::parse_iso_tdb("2026-09-23T17:25:09.195Z", &lsk).unwrap();
        assert!((records[0].t - expect).abs() < 1e-9);
    }

    #[test]
    fn raw_without_celsius_measurement_is_refused() {
        let lsk = test_lsk();
        let fahrenheit = r#"[{"phenomenon":"Temperatur","unit":"°F","value":"61.0","lat":47.0,"lon":7.0,"createdAt":"2026-09-23T17:25:09.195Z"}]"#;
        assert!(parse_opensensemap_text(fahrenheit, &lsk).is_none());
        assert!(parse_opensensemap_text("", &lsk).is_none());
    }
}
