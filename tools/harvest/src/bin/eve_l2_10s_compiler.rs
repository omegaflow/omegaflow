use omegaflow::archivar::embedded_lsk;
use omegaflow::archivar::eve::{MAGIC, parse_bin, parse_l2_10s_fits};
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::cdn::keep_local;
use omegaflow::inflate::gunzip;

const CDN_TAG: &str = "lasp.colorado.edu-eve";
const BASE: &str = "https://lasp.colorado.edu/eve/data_access/evewebdata/products/level2";
const MAX_HOURS_PER_RUN: i64 = 6;
const PRODUCT_TAG: &str = "008_01";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_i64(args: &[String], name: &str) -> Result<i64, String> {
    let raw = arg_value(args, name).ok_or_else(|| format!("{name} absent — refused"))?;
    raw.parse::<i64>()
        .map_err(|_| format!("{name} {raw} carries no integer"))
}

fn read_gz_fits(path: &str) -> Result<Vec<u8>, String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    if raw.len() < 2 || raw[0] != 0x1f || raw[1] != 0x8b {
        return Err(format!(
            "{path}: not gzip — the EVE L2 file contract is gzip"
        ));
    }
    gunzip(&raw).ok_or_else(|| format!("{path}: gunzip returned void"))
}

fn url_of(year: i64, doy: i64, hour: i64) -> String {
    format!("{BASE}/{year}/{doy:03}/EVL_L2_{year}{doy:03}_{hour:02}_{PRODUCT_TAG}.fit.gz")
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = arg_value(args, "--out").ok_or("--out <eve_l2_10s.bin> absent — refused")?;
    let lsk = embedded_lsk().ok_or("the embedded leap-second table stays unread")?;
    let mut records: Vec<(f64, f64, u32)> = Vec::new();
    let mut files = 0usize;
    if let Some(path) = arg_value(args, "--file") {
        let fits = read_gz_fits(&path)?;
        let mut parsed = parse_l2_10s_fits(&fits, &lsk).map_err(|e| format!("{path}: {e}"))?;
        eprintln!("{path}: {} line records kept", parsed.len());
        records.append(&mut parsed);
        files = 1;
    } else {
        let year = parse_i64(args, "--year")?;
        let doy = parse_i64(args, "--doy")?;
        let start_hour = parse_i64(args, "--start-hour")?;
        let end_hour = parse_i64(args, "--end-hour")?;
        if !(1..=366).contains(&doy) {
            return Err(format!("--doy {doy} lies outside 1..=366"));
        }
        if !(0..=23).contains(&start_hour) || !(0..=23).contains(&end_hour) {
            return Err(format!("hours {start_hour}..{end_hour} lie outside 0..=23"));
        }
        if start_hour > end_hour {
            return Err(format!(
                "--start-hour {start_hour} above --end-hour {end_hour}"
            ));
        }
        let span = end_hour - start_hour + 1;
        if span > MAX_HOURS_PER_RUN {
            return Err(format!(
                "hour window {span} exceeds the {MAX_HOURS_PER_RUN}-hour run bound"
            ));
        }
        for hour in start_hour..=end_hour {
            let url = url_of(year, doy, hour);
            let gz = fetch_raw_bytes(&url).ok_or_else(|| format!("{url}: fetch returned void"))?;
            if gz.len() < 2 || gz[0] != 0x1f || gz[1] != 0x8b {
                return Err(format!("{url}: response is not gzip"));
            }
            let fits = gunzip(&gz).ok_or_else(|| format!("{url}: gunzip returned void"))?;
            let mut parsed = parse_l2_10s_fits(&fits, &lsk).map_err(|e| format!("{url}: {e}"))?;
            eprintln!("{url}: {} line records kept", parsed.len());
            records.append(&mut parsed);
            files += 1;
        }
    }
    records.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    records.dedup_by(|a, b| a.0 == b.0 && a.2 == b.2);
    if records.is_empty() {
        return Err(format!(
            "{out}: no records from {files} file(s) — the bin stays unwritten (0 honored)"
        ));
    }
    let mut buf = Vec::with_capacity(8 + records.len() * 20);
    buf.extend_from_slice(&MAGIC);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for (t, v, idx) in &records {
        buf.extend_from_slice(&t.to_le_bytes());
        buf.extend_from_slice(&v.to_le_bytes());
        buf.extend_from_slice(&idx.to_le_bytes());
    }
    std::fs::write(&out, &buf).map_err(|e| format!("write {out}: {e}"))?;
    let read = std::fs::read(&out).map_err(|e| format!("read {out}: {e}"))?;
    if read != buf {
        return Err(format!("{out}: read-back differs from the compiled bytes"));
    }
    let back = parse_bin(&read).ok_or_else(|| format!("{out}: EVL1 read-back returned void"))?;
    if back.len() != records.len() {
        return Err(format!(
            "{out}: read-back carries {} of {} records",
            back.len(),
            records.len()
        ));
    }
    let (t0, _, _) = records[0];
    let (t1, _, _) = records[records.len() - 1];
    eprintln!(
        "{out}: {} records ({} B), {} file(s), epoch_tdb {:.0}..{:.0}",
        records.len(),
        buf.len(),
        files,
        t0,
        t1
    );
    if ci_mode && !keep_local(CDN_TAG, &out) {
        return Err(format!("{out}: CDN upload returned void"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("eve_l2_10s_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hour_name_follows_the_level2_product_contract() {
        assert_eq!(
            url_of(2014, 1, 0),
            "https://lasp.colorado.edu/eve/data_access/evewebdata/products/level2/2014/001/EVL_L2_2014001_00_008_01.fit.gz"
        );
    }

    #[test]
    fn the_run_bound_keeps_a_small_window() {
        assert!(MAX_HOURS_PER_RUN <= 6);
    }
}
