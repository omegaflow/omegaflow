use omegaflow::archivar::fetch_raw;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;

const CHANNELS: [&str; 5] = ["xx", "xka", "kaka", "up", "down"];
const DATA_TYPES: [u8; 2] = [2, 40];
const NETLOC: &str = "zenodo.org";
const COMPILER: &str = "tools/harvest/src/bin/bepicolombo_plasma_compiler.rs";
const DEFAULT_URL: &str = "https://zenodo.org/api/records/17813314/files/SCE1_2021_HGA_MEANR4ONR6_KaTSelfCal_DST1Cal_60s_XX_KK_MT_plasmacalib.txt/content";
const DEFAULT_OUT: &str = "sources/zenodo.org/bepicolombo_plasma.txt";

#[derive(Clone, Debug, PartialEq)]
struct PlasmaRow {
    dtype: u8,
    epoch: f64,
    values: [f64; 5],
}

#[derive(Clone, Debug, PartialEq)]
struct Series {
    dtype: u8,
    channel: u8,
    pairs: Vec<(f64, f64)>,
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn unit_of(dtype: u8) -> Option<&'static str> {
    match dtype {
        2 => Some("Hz"),
        40 => Some("km"),
        _ => None,
    }
}

fn parse_text(text: &str) -> Option<Vec<PlasmaRow>> {
    let mut rows: Vec<PlasmaRow> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let Some(dtype) = it.next().and_then(|t| t.parse::<u8>().ok()) else {
            continue;
        };
        if unit_of(dtype).is_none() {
            continue;
        }
        let Some(epoch) = it.next().and_then(|t| t.parse::<f64>().ok()) else {
            continue;
        };
        if !epoch.is_finite() {
            continue;
        }
        let mut values = [0.0f64; 5];
        let mut complete = true;
        for slot in values.iter_mut() {
            match it.next().and_then(|t| t.parse::<f64>().ok()) {
                Some(v) if v.is_finite() => *slot = v,
                _ => {
                    complete = false;
                    break;
                }
            }
        }
        if !complete || it.next().is_some() {
            continue;
        }
        rows.push(PlasmaRow {
            dtype,
            epoch,
            values,
        });
    }
    if rows.is_empty() { None } else { Some(rows) }
}

fn to_series(rows: &[PlasmaRow]) -> Vec<Series> {
    let mut out: Vec<Series> = Vec::new();
    for dtype in DATA_TYPES {
        for channel in 0..CHANNELS.len() {
            let pairs: Vec<(f64, f64)> = rows
                .iter()
                .filter(|r| r.dtype == dtype)
                .map(|r| (r.epoch, r.values[channel]))
                .collect();
            if !pairs.is_empty() {
                out.push(Series {
                    dtype,
                    channel: channel as u8,
                    pairs,
                });
            }
        }
    }
    out
}

fn emit(text: &str, out: &str, source: &str) {
    let Some(rows) = parse_text(text) else {
        eprintln!("{source}: no 7-column plasma row parses — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let series = to_series(&rows);
    if series.is_empty() {
        eprintln!(
            "{source}: no channel carries a unit (data type 2|40) — the bin stays unwritten (0 honored)"
        );
        std::process::exit(1);
    }
    if let Some(parent) = std::path::Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).ok();
    }
    let raw = text.as_bytes();
    if std::fs::write(out, raw).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    match omegaflow::bepicolombo::parse_series(raw) {
        Some(parsed) if parsed.len() == rows.len() * CHANNELS.len() => {
            eprintln!(
                "{out}: {} rows, {} series, {} bytes, raw text parses",
                rows.len(),
                series.len(),
                raw.len()
            );
        }
        _ => {
            eprintln!("{out}: raw text parse void — the text stays unverified");
            std::process::exit(1);
        }
    }
    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{NETLOC}/{out_name}");
    println!("origin {source}");
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(text.as_bytes()));
    println!("format bepicolombo_plasma");
    println!("epoch seconds past J2000 (as published)");
    for s in &series {
        let unit = match unit_of(s.dtype) {
            Some(u) => u,
            None => continue,
        };
        println!(
            "series dtype {} channel {} unit {} pairs {}",
            s.dtype,
            CHANNELS[s.channel as usize],
            unit,
            s.pairs.len()
        );
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => DEFAULT_OUT.to_string(),
    };
    let (text, source) = match arg_value(&args, "--file") {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(t) => (t, path),
            Err(_) => {
                eprintln!("{path} unreadable — the bin stays unwritten (0 honored)");
                std::process::exit(1);
            }
        },
        None => {
            let url = match arg_value(&args, "--url") {
                Some(u) => u,
                None => DEFAULT_URL.to_string(),
            };
            match fetch_raw(&url, None, &[]) {
                Some(t) => (t, url),
                None => {
                    eprintln!("{url} fetch void — the bin stays unwritten (0 honored)");
                    std::process::exit(1);
                }
            }
        }
    };
    emit(&text, &out, &source);
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured() -> &'static str {
        " 2   668655362.000   0.04883576   0.00000000   0.00809027   0.04156590   0.00000000\n\
         2   668655422.000   0.04346983   0.00000000   0.00719753   0.03699875   0.00000000\n\
         40  668655362.000   0.00100000   0.00000000   0.00020000   0.00080000   0.00000000\n\
         7   668655362.000   0.00000000   0.00000000   0.00000000   0.00000000   0.00000000\n\
         2   668655482.000   0.03073454   0.00000000   0.00508739   0.02615929\n"
    }

    #[test]
    fn unit_follows_the_data_type() {
        assert_eq!(unit_of(2), Some("Hz"));
        assert_eq!(unit_of(40), Some("km"));
        assert_eq!(unit_of(7), None);
    }

    #[test]
    fn parse_reads_the_measured_header_and_skips_unclassifiable_rows() {
        let rows = parse_text(measured()).expect("the measured rows parse");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].dtype, 2);
        assert_eq!(rows[0].epoch, 668655362.0);
        assert_eq!(
            rows[0].values,
            [0.04883576, 0.0, 0.00809027, 0.0415659, 0.0]
        );
        assert_eq!(rows[1].dtype, 2);
        assert_eq!(rows[2].dtype, 40);
        assert_eq!(rows[2].values, [0.001, 0.0, 0.0002, 0.0008, 0.0]);
    }

    #[test]
    fn to_series_groups_by_data_type_and_channel() {
        let rows = parse_text(measured()).unwrap();
        let series = to_series(&rows);
        assert_eq!(series.len(), 10);
        let xx2 = series
            .iter()
            .find(|s| s.dtype == 2 && s.channel == 0)
            .expect("the type 2 X/X series stands");
        assert_eq!(xx2.pairs.len(), 2);
        assert_eq!(xx2.pairs[0], (668655362.0, 0.04883576));
        let kaka40 = series
            .iter()
            .find(|s| s.dtype == 40 && s.channel == 2)
            .expect("the type 40 Ka/Ka series stands");
        assert_eq!(kaka40.pairs.len(), 1);
        assert_eq!(kaka40.pairs[0], (668655362.0, 0.0002));
    }

    #[test]
    fn raw_text_roundtrip_preserves_series() {
        let rows = parse_text(measured()).unwrap();
        let series = to_series(&rows);
        let parsed = omegaflow::bepicolombo::parse_series(measured().as_bytes()).unwrap();
        assert_eq!(parsed.len(), rows.len() * CHANNELS.len());
        assert_eq!(series.len(), 10);
    }

    #[test]
    fn raw_text_reader_rejects_foreign_text() {
        assert!(omegaflow::bepicolombo::parse_series(b"XXXX").is_none());
        assert!(omegaflow::bepicolombo::parse_series(b"BCPL").is_none());
    }
}
