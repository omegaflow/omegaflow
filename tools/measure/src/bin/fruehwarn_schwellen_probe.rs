
use omegaflow::archivar::{JsonVal, fetch_raw, parse_json, scalar_of};

const NOAA_G_SCALE_URL: &str = "https://www.swpc.noaa.gov/noaa-scales-explanation";
const KP_DOI: &str = "10.1029/2020SW002641";
const KP_ABOUT_URL: &str = "https://kp.gfz.de/en/about-kp";
const KP_FORMAT_URL: &str = "https://kp.gfz.de/app/format/Kp_ap.txt";
const INTERMAGNET_DOI: &str = "10.48440/INTERMAGNET.2025.001";
const INTERMAGNET_CITATION: &str = "Bracke, S., INTERMAGNET Operations Committee, and INTERMAGNET Executive Council, 2025. INTERMAGNET Technical Reference Manual, Version 5.3.2. GFZ Data Services";
const GFZ_KP_URL: &str = "https://kp.gfz.de/app/json/";
const HAPI_STATION_URL: &str =
    "https://imag-data.bgs.ac.uk/GIN_V1/hapi/data?id={station}/best-avail/PT1M/xyzf";
const FILL_NT: f64 = 99999.0;
const MINUTE: f64 = 60.0;
const HOUR: f64 = 3600.0;
const DAY: f64 = 86400.0;
const KP_INTERVAL_S: f64 = 3.0 * HOUR;
const KP_STATION_COUNT: usize = 13;
const KP_THIRDS_MAX: i16 = 27;
const KP_THIRD_TOLERANCE: f64 = 0.002;
const DBDT_MIN_DT_S: f64 = MINUTE - 2.0;
const DBDT_MAX_DT_S: f64 = MINUTE + 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GScale {
    G1,
    G2,
    G3,
    G4,
    G5,
}

impl GScale {
    fn from_thirds(thirds: i16) -> Option<Self> {
        match thirds {
            15..=17 => Some(Self::G1),
            18..=20 => Some(Self::G2),
            21..=23 => Some(Self::G3),
            24..=26 => Some(Self::G4),
            27 => Some(Self::G5),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::G1 => "G1",
            Self::G2 => "G2",
            Self::G3 => "G3",
            Self::G4 => "G4",
            Self::G5 => "G5",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::G1 => "Minor",
            Self::G2 => "Moderate",
            Self::G3 => "Strong",
            Self::G4 => "Severe",
            Self::G5 => "Extreme",
        }
    }

    fn kp_physical_measure(self) -> &'static str {
        match self {
            Self::G1 => "Kp = 5",
            Self::G2 => "Kp = 6",
            Self::G3 => "Kp = 7",
            Self::G4 => "Kp = 8, including a 9-",
            Self::G5 => "Kp = 9",
        }
    }

    fn lower_thirds(self) -> i16 {
        match self {
            Self::G1 => 15,
            Self::G2 => 18,
            Self::G3 => 21,
            Self::G4 => 24,
            Self::G5 => 27,
        }
    }
}

fn kp_to_thirds(kp: f64) -> Option<i16> {
    if !kp.is_finite() || !(0.0..=9.0).contains(&kp) {
        return None;
    }
    let scaled = kp * 3.0;
    let thirds = scaled.round() as i16;
    if (scaled - thirds as f64).abs() > KP_THIRD_TOLERANCE {
        return None;
    }
    Some(thirds)
}

fn parse_kp_token(token: &str) -> Option<i16> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let (body, shift): (&str, i16) = match token.as_bytes().last().copied() {
        Some(b'o') | Some(b'O') => (&token[..token.len() - 1], 0),
        Some(b'+') => (&token[..token.len() - 1], 1),
        Some(b'-') => (&token[..token.len() - 1], -1),
        _ => return None,
    };
    let base: i16 = body.parse().ok()?;
    if !(0..=9).contains(&base) {
        return None;
    }
    let thirds = base * 3 + shift;
    if (0..=KP_THIRDS_MAX).contains(&thirds) {
        Some(thirds)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
struct KpEvent {
    kp: f64,
    thirds: Option<i16>,
    g: Option<GScale>,
    datetime: String,
    status: String,
}

#[derive(Debug, Clone)]
struct KpStats {
    total: usize,
    off_grid: usize,
    g_counts: [usize; 5],
    max: Option<KpEvent>,
}

fn parse_kp_json(text: &str) -> Option<KpStats> {
    let root = parse_json(text)?;
    let JsonVal::Obj(map) = root else {
        return None;
    };
    let JsonVal::Arr(kps) = map.get("Kp")? else {
        return None;
    };
    let JsonVal::Arr(dates) = map.get("datetime")? else {
        return None;
    };
    let JsonVal::Arr(statuses) = map.get("status")? else {
        return None;
    };
    if kps.len() != dates.len() || kps.len() != statuses.len() {
        return None;
    }
    let mut stats = KpStats {
        total: 0,
        off_grid: 0,
        g_counts: [0; 5],
        max: None,
    };
    for ((kp_val, date_val), status_val) in kps.iter().zip(dates.iter()).zip(statuses.iter()) {
        let Some(kp) = scalar_of(kp_val) else {
            stats.off_grid += 1;
            stats.total += 1;
            continue;
        };
        let JsonVal::Str(datetime) = date_val else {
            stats.off_grid += 1;
            stats.total += 1;
            continue;
        };
        let JsonVal::Str(status) = status_val else {
            stats.off_grid += 1;
            stats.total += 1;
            continue;
        };
        stats.total += 1;
        let thirds = kp_to_thirds(kp);
        let Some(k) = thirds else {
            stats.off_grid += 1;
            continue;
        };
        let g = GScale::from_thirds(k);
        if let Some(level) = g {
            let idx = match level {
                GScale::G1 => 0,
                GScale::G2 => 1,
                GScale::G3 => 2,
                GScale::G4 => 3,
                GScale::G5 => 4,
            };
            stats.g_counts[idx] += 1;
        }
        if stats.max.as_ref().is_none_or(|current| {
            kp > current.kp || (kp == current.kp && datetime > &current.datetime)
        }) {
            stats.max = Some(KpEvent {
                kp,
                thirds: Some(k),
                g,
                datetime: datetime.clone(),
                status: status.clone(),
            });
        }
    }
    Some(stats)
}

struct DbdtSeries {
    values: Vec<(f64, f64)>,
    total_rows: usize,
    skipped_fill: usize,
    skipped_gap: usize,
}

fn valid_nt(v: f64) -> bool {
    v.is_finite() && v != FILL_NT
}

fn dbdt_minute_series(samples: &[(f64, f64, f64, f64)]) -> DbdtSeries {
    let mut out = Vec::new();
    let mut skipped_fill = 0usize;
    let mut skipped_gap = 0usize;
    for pair in samples.windows(2) {
        let (t0, x0, y0, z0) = pair[0];
        let (t1, x1, y1, z1) = pair[1];
        let valid = [t0, x0, y0, z0, t1, x1, y1, z1]
            .iter()
            .all(|v| v.is_finite());
        if !valid
            || !valid_nt(x0)
            || !valid_nt(y0)
            || !valid_nt(z0)
            || !valid_nt(x1)
            || !valid_nt(y1)
            || !valid_nt(z1)
        {
            skipped_fill += 1;
            continue;
        }
        let dt = t1 - t0;
        if !(DBDT_MIN_DT_S..=DBDT_MAX_DT_S).contains(&dt) {
            skipped_gap += 1;
            continue;
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dz = z1 - z0;
        out.push((t1, (dx * dx + dy * dy + dz * dz).sqrt()));
    }
    DbdtSeries {
        values: out,
        total_rows: samples.len(),
        skipped_fill,
        skipped_gap,
    }
}

#[derive(Debug, Clone, Copy)]
struct SeriesStats {
    n: usize,
    min: f64,
    median: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

fn stats_from_values(series: &[(f64, f64)]) -> Option<SeriesStats> {
    let mut vals: Vec<f64> = series
        .iter()
        .map(|(_, v)| *v)
        .filter(|v| v.is_finite())
        .collect();
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let n = vals.len();
    let median = if n % 2 == 1 {
        vals[n / 2]
    } else {
        0.5 * (vals[n / 2 - 1] + vals[n / 2])
    };
    let nearest_rank = |p: f64| -> f64 {
        let rank = (p * n as f64).ceil() as usize;
        vals[rank.saturating_sub(1).min(n - 1)]
    };
    Some(SeriesStats {
        n,
        min: vals[0],
        median,
        p95: nearest_rank(0.95),
        p99: nearest_rank(0.99),
        max: vals[n - 1],
    })
}

fn parse_hapi_dbdt(text: &str) -> Option<DbdtSeries> {
    let root = parse_json(text)?;
    let JsonVal::Obj(map) = root else {
        return None;
    };
    let JsonVal::Arr(rows) = map.get("data")? else {
        return None;
    };
    let mut samples = Vec::new();
    for row in rows {
        let JsonVal::Arr(cells) = row else {
            continue;
        };
        let Some(t) = cells.first().and_then(|c| match c {
            JsonVal::Str(s) => iso_to_unix(s),
            _ => None,
        }) else {
            continue;
        };
        let Some(JsonVal::Arr(vec)) = cells.get(1) else {
            continue;
        };
        let (Some(x), Some(y), Some(z)) = (
            vec.first().and_then(scalar_of),
            vec.get(1).and_then(scalar_of),
            vec.get(2).and_then(scalar_of),
        ) else {
            continue;
        };
        samples.push((t, x, y, z));
    }
    Some(dbdt_minute_series(&samples))
}

fn iso_to_unix(s: &str) -> Option<f64> {
    let s = s.trim();
    let (date, time) = if let Some((d, t)) = s.split_once('T') {
        (d, t)
    } else {
        s.split_once(' ')?
    };
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: i64 = dp.next()?.parse().ok()?;
    let d: i64 = dp.next()?.parse().ok()?;
    let t = time.split(['.', 'Z', 'z']).next()?;
    let mut tp = t.split(':');
    let hh: i64 = tp.next()?.parse().ok()?;
    let mm: i64 = tp.next().unwrap_or("0").parse().ok()?;
    let ss: i64 = tp.next().unwrap_or("0").parse().ok()?;
    let a = (14 - m) / 12;
    let yy = y + 4800 - a;
    let jdn =
        d + (153 * (m + 12 * a - 3) + 2) / 5 + 365 * yy + yy / 4 - yy / 100 + yy / 400 - 32045;
    Some((jdn - 2440588) as f64 * DAY + hh as f64 * HOUR + mm as f64 * MINUTE + ss as f64)
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

fn print_descriptors() {
    println!("=== early warning — measured thresholds and descriptors ===");
    println!("NOAA G-Skala | source {NOAA_G_SCALE_URL}");
    for level in [GScale::G1, GScale::G2, GScale::G3, GScale::G4, GScale::G5] {
        println!(
            "  {} ({}) | {} | lower bound {} thirds ({:.3})",
            level.label(),
            level.description(),
            level.kp_physical_measure(),
            level.lower_thirds(),
            level.lower_thirds() as f64 / 3.0
        );
    }
    println!(
        "IAGA-endorsed Kp | doi:{KP_DOI} | source {KP_ABOUT_URL} and {KP_FORMAT_URL} | {KP_STATION_COUNT} observatories | interval {:.0} s | scale 0o..9o in thirds (0..{KP_THIRDS_MAX}) | GFZ official provider",
        KP_INTERVAL_S
    );
    println!(
        "INTERMAGNET | doi:{INTERMAGNET_DOI} | {INTERMAGNET_CITATION} | cadence 60 s centered on UTC minute mm:00 | components X north, Y east, Z down in nT | definitive accuracy ±5 nT | vector resolution 0.1 nT | filter 19 samples × 5 s Gaussian | ≥90% availability rule | IAF missing value 999999 tenths nT (HAPI fill 99999.0 nT)"
    );
    println!(
        "dB/dt risk measure | |ΔB|/Δt mit ΔB = B(t) - B(t-1 min), |ΔB| = sqrt(ΔX² + ΔY² + ΔZ²), unit nT/min, from INTERMAGNET 1-min X/Y/Z, accepted spacing 60 ± 2 s, fill 99999.0 nT skipped | no normative risk-class threshold assigned"
    );
}

fn run_kp_measure(start: Option<&str>, end: Option<&str>) {
    let (Some(start), Some(end)) = (start, end) else {
        println!("Kp measurement: pending — --kp-start and --kp-end not both named");
        return;
    };
    let url =
        format!("{GFZ_KP_URL}?start={start}&end={end}&index=Kp&status=def,nowcast&format=JSON");
    let Some(body) = fetch_raw(&url, None, &[]) else {
        println!("Kp measurement: pending — {url} fetch void");
        return;
    };
    let Some(stats) = parse_kp_json(&body) else {
        println!("Kp measurement: pending — {url} carries no GFZ Kp JSON");
        return;
    };
    println!(
        "Kp measurement | window {start}..{end} | n={} | off_grid={} | G1={} G2={} G3={} G4={} G5={}",
        stats.total,
        stats.off_grid,
        stats.g_counts[0],
        stats.g_counts[1],
        stats.g_counts[2],
        stats.g_counts[3],
        stats.g_counts[4]
    );
    match stats.max {
        Some(event) => {
            let thirds = event
                .thirds
                .map_or_else(|| "off-grid".to_string(), |k| k.to_string());
            println!(
                "  max Kp = {:.3} ({thirds} thirds) | class {} | datetime {} | status {}",
                event.kp,
                event.g.map_or("G0", GScale::label),
                event.datetime,
                event.status
            );
        }
        None => println!("  max Kp: pending — no on-grid Kp value in the window"),
    }
}

fn run_dbdt_measure(station: Option<&str>, start: Option<&str>, end: Option<&str>) {
    let (Some(station), Some(start), Some(end)) = (station, start, end) else {
        println!(
            "dB/dt measurement: pending — --station, --dbdt-start and --dbdt-end not all named"
        );
        return;
    };
    let url = format!(
        "{}&time.min={start}&time.max={end}&format=json",
        HAPI_STATION_URL.replace("{station}", &station.to_lowercase())
    );
    let Some(body) = fetch_raw(&url, None, &[]) else {
        println!("dB/dt measurement: pending — {url} fetch void");
        return;
    };
    let Some(series) = parse_hapi_dbdt(&body) else {
        println!("dB/dt measurement: pending — {url} carries no HAPI data");
        return;
    };
    println!(
        "dB/dt measurement | station {station} | window {start}..{end} | rows={} | values={} | skipped_fill={} | skipped_gap={}",
        series.total_rows,
        series.values.len(),
        series.skipped_fill,
        series.skipped_gap
    );
    match stats_from_values(&series.values) {
        Some(stats) => println!(
            "  n={} | min={:.3} | median={:.3} | p95={:.3} | p99={:.3} | max={:.3} nT/min",
            stats.n, stats.min, stats.median, stats.p95, stats.p99, stats.max
        ),
        None => println!("  distribution: pending — no paired one-minute sample"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    print_descriptors();
    println!();
    let example_tokens = ["5-", "5o", "5+", "6-"];
    let parsed: Vec<String> = example_tokens
        .iter()
        .map(|token| match parse_kp_token(token) {
            Some(k) => format!("{token}={k}"),
            None => format!("{token}=pending"),
        })
        .collect();
    println!("Kp notation (thirds): {}", parsed.join(" "));
    run_kp_measure(arg_after(&args, "--kp-start"), arg_after(&args, "--kp-end"));
    run_dbdt_measure(
        arg_after(&args, "--station"),
        arg_after(&args, "--dbdt-start"),
        arg_after(&args, "--dbdt-end"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noaa_g_scale_thresholds_match_noaa_scales_explanation() {
        assert_eq!(GScale::from_thirds(14), None);
        assert_eq!(GScale::from_thirds(15), Some(GScale::G1));
        assert_eq!(GScale::from_thirds(17), Some(GScale::G1));
        assert_eq!(GScale::from_thirds(18), Some(GScale::G2));
        assert_eq!(GScale::from_thirds(21), Some(GScale::G3));
        assert_eq!(GScale::from_thirds(24), Some(GScale::G4));
        assert_eq!(GScale::from_thirds(26), Some(GScale::G4));
        assert_eq!(GScale::from_thirds(27), Some(GScale::G5));
        assert_eq!(GScale::G4.kp_physical_measure(), "Kp = 8, including a 9-");
    }

    #[test]
    fn kp_thirds_match_gfz_format_values() {
        assert_eq!(kp_to_thirds(0.667), Some(2));
        assert_eq!(kp_to_thirds(1.000), Some(3));
        assert_eq!(kp_to_thirds(1.333), Some(4));
        assert_eq!(kp_to_thirds(4.667), Some(14));
        assert_eq!(kp_to_thirds(5.000), Some(15));
        assert_eq!(kp_to_thirds(8.667), Some(26));
        assert_eq!(kp_to_thirds(9.000), Some(27));
        assert_eq!(kp_to_thirds(5.001), None);
    }

    #[test]
    fn kp_token_matches_iaga_notation() {
        assert_eq!(parse_kp_token("1-"), Some(2));
        assert_eq!(parse_kp_token("1o"), Some(3));
        assert_eq!(parse_kp_token("1+"), Some(4));
        assert_eq!(parse_kp_token("5-"), Some(14));
        assert_eq!(parse_kp_token("5o"), Some(15));
        assert_eq!(parse_kp_token("5+"), Some(16));
        assert_eq!(parse_kp_token("6-"), Some(17));
        assert_eq!(parse_kp_token("9-"), Some(26));
        assert_eq!(parse_kp_token("9o"), Some(27));
        assert_eq!(parse_kp_token("0-"), None);
    }

    #[test]
    fn kp_json_classification_matches_noaa_g_scale() {
        let body = r#"{
            "Kp":[4.667,5.000,5.667,6.000,7.000,8.000,8.667,9.000],
            "datetime":["2026-01-01T00:00:00Z","2026-01-01T03:00:00Z","2026-01-01T06:00:00Z","2026-01-01T09:00:00Z","2026-01-01T12:00:00Z","2026-01-01T15:00:00Z","2026-01-01T18:00:00Z","2026-01-01T21:00:00Z"],
            "status":["def","def","def","def","def","def","def","def"]
        }"#;
        let stats = parse_kp_json(body).expect("GFZ-shaped Kp JSON parses");
        assert_eq!(stats.total, 8);
        assert_eq!(stats.off_grid, 0);
        assert_eq!(stats.g_counts, [2, 1, 1, 2, 1]);
        let max = stats.max.expect("max Kp present");
        assert_eq!(max.kp, 9.000);
        assert_eq!(max.g, Some(GScale::G5));
    }

    #[test]
    fn dbdt_minute_series_matches_intermagnet_xyz_difference() {
        let samples = vec![
            (0.0, 100.0, 200.0, 300.0),
            (60.0, 103.0, 204.0, 300.0),
            (120.0, 103.0, 204.0, 311.0),
            (180.0, FILL_NT, 204.0, 311.0),
            (240.0, 103.0, 204.0, 311.0),
            (420.0, 103.0, 204.0, 311.0),
        ];
        let series = dbdt_minute_series(&samples);
        assert_eq!(series.total_rows, 6);
        assert_eq!(series.skipped_fill, 2);
        assert_eq!(series.skipped_gap, 1);
        assert_eq!(series.values.len(), 2);
        assert!((series.values[0].1 - 5.0).abs() < 1e-12);
        assert!((series.values[1].1 - 11.0).abs() < 1e-12);
    }

    #[test]
    fn hapi_parser_matches_intermagnet_minute_rows() {
        let body = r#"{"HAPI":"3.1","status":{"code":1200,"message":"ok"},"data":[
            ["2026-12-20T00:00Z",[11158.9,2170.0,52498.7],53715.6],
            ["2026-12-20T00:01Z",[11161.9,2173.0,52498.7],53717.6],
            ["2026-12-20T00:03Z",[11161.9,2173.0,52498.7],53717.6]
        ]}"#;
        let series = parse_hapi_dbdt(body).expect("HAPI JSON parses");
        assert_eq!(series.total_rows, 3);
        assert_eq!(series.values.len(), 1);
        assert!((series.values[0].1 - 5.0).abs() < 1e-12);
        assert_eq!(series.skipped_gap, 1);
    }

    #[test]
    fn stats_percentiles_match_rank_definition() {
        let series: Vec<(f64, f64)> = (1..=100).map(|i| (i as f64, i as f64)).collect();
        let stats = stats_from_values(&series).expect("non-empty series");
        assert_eq!(stats.n, 100);
        assert_eq!(stats.min, 1.0);
        assert_eq!(stats.median, 50.5);
        assert_eq!(stats.p95, 95.0);
        assert_eq!(stats.p99, 99.0);
        assert_eq!(stats.max, 100.0);
    }
}
