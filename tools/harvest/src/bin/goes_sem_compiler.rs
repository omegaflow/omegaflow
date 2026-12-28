use omegaflow::archivar::fetch::read_text_url_or_file;
use omegaflow::archivar::goes_sem::{parse_epead_csv, parse_tsv};
use omegaflow::archivar::{fetch_raw, series_tsv};
use omegaflow::lsk::{days_from_civil, parse as parse_lsk};

const BASE: &str = "https://www.ncei.noaa.gov/data/goes-space-environment-monitor/access/avg";
const SATS: [&str; 2] = ["goes13", "goes15"];

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn month_days(year: i64, month: i64) -> Option<i64> {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    Some(days_from_civil(ny, nm, 1)? - days_from_civil(year, month, 1)?)
}

fn month_url(sat: &str, year: i64, month: i64) -> Option<String> {
    let prefix = format!("g{}", sat.strip_prefix("goes")?);
    let days = month_days(year, month)?;
    let start = format!("{year:04}{month:02}01");
    let end = format!("{year:04}{month:02}{days:02}");
    Some(format!(
        "{BASE}/{year:04}/{month:02}/{sat}/csv/{prefix}_epead_e13ew_5m_{start}_{end}.csv"
    ))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            eprintln!("--out absent");
            std::process::exit(1);
        }
    };
    let lsk_text = match arg_value(&args, "--lsk").and_then(|p| read_text_url_or_file(&p)) {
        Some(t) => t,
        None => {
            eprintln!("--lsk absent — the TDB conversion stays void");
            std::process::exit(1);
        }
    };
    let lsk = match parse_lsk(&lsk_text) {
        Some(v) => v,
        None => {
            eprintln!("--lsk parses void");
            std::process::exit(1);
        }
    };

    let mut sources = Vec::new();
    if let Some(input) = arg_value(&args, "--input") {
        sources.push(input);
    } else {
        let start_year: i64 = match arg_value(&args, "--start-year").and_then(|v| v.parse().ok()) {
            Some(v) => v,
            None => {
                eprintln!("--start-year absent");
                std::process::exit(1);
            }
        };
        let end_year: i64 = match arg_value(&args, "--end-year").and_then(|v| v.parse().ok()) {
            Some(v) => v,
            None => {
                eprintln!("--end-year absent");
                std::process::exit(1);
            }
        };
        if end_year < start_year {
            eprintln!("--end-year {end_year} lies before --start-year {start_year}");
            std::process::exit(1);
        }
        for year in start_year..=end_year {
            for month in 1..=12 {
                for sat in SATS {
                    match month_url(sat, year, month) {
                        Some(url) => sources.push(url),
                        None => {
                            eprintln!("{sat} {year}-{month:02}: month url void");
                            std::process::exit(1);
                        }
                    }
                }
            }
        }
    }

    let mut records = Vec::new();
    let mut fetched = 0usize;
    for source in &sources {
        let text = if source.starts_with("http://") || source.starts_with("https://") {
            match fetch_raw(source, None, &[]) {
                Some(t) => t,
                None => {
                    eprintln!("{source}: fetch void — month skipped");
                    continue;
                }
            }
        } else {
            match std::fs::read_to_string(source) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("{source}: read void ({e})");
                    continue;
                }
            }
        };
        fetched += 1;
        match parse_epead_csv(&text, &lsk) {
            Some(rows) => {
                eprintln!("{source}: {} kept value(s)", rows.len());
                records.extend(rows);
            }
            None => eprintln!("{source}: EPEAD CSV parses void — skipped"),
        }
    }
    let Some(tsv) = series_tsv::write_triples(&records) else {
        eprintln!("{out}: no measured GOES-SEM value left — table stays unwritten (0 honored)");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
        && std::fs::create_dir_all(parent).is_err()
    {
        eprintln!("{out}: parent directory stays unwritten");
        std::process::exit(1);
    }
    if let Err(e) = std::fs::write(&out, tsv.as_bytes()) {
        eprintln!("write {out} returned void: {e}");
        std::process::exit(1);
    }
    match parse_tsv(tsv.as_bytes()) {
        Some(parsed) if parsed.len() == records.len() => {
            println!("format goes_sem");
            println!("compiler tools/harvest/src/bin/goes_sem_compiler.rs");
            println!("records {}", parsed.len());
            println!("sources {}", fetched);
            eprintln!("{out}: {} records, roundtrip parses", parsed.len());
        }
        _ => {
            eprintln!("{out}: roundtrip parse void — table stays unverified");
            std::process::exit(1);
        }
    }
}
