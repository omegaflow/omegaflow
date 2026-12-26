use omegaflow::archivar::esacci_sst::scan_raw;
use omegaflow::lsk::days_from_civil;
use std::process::Command;

const BASE: &str = "https://dap.ceda.ac.uk/neodc/eocis/data/global_and_regional/sea_surface_temperature/CDR_v3/Analysis/L4/v3.0.1";

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .arg("-sSf")
        .arg("--retry")
        .arg("2")
        .arg("--max-time")
        .arg("600")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        eprintln!(
            "fetch http {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn product_of(year: i64) -> &'static str {
    if year <= 2021 { "CDR3.0" } else { "ICDR3.0" }
}

fn day_url(year: i64, month: i64, day: i64) -> String {
    let product = product_of(year);
    format!(
        "{BASE}/{year:04}/{month:02}/{day:02}/{year:04}{month:02}{day:02}120000-ESACCI-L4_GHRSST-SSTdepth-OSTIA-GLOB_{product}-v02.0-fv01.0.nc"
    )
}

fn parse_date(date: &str) -> Option<(i64, i64, i64)> {
    let year: i64 = date.get(0..4)?.parse().ok()?;
    let month: i64 = date.get(5..7)?.parse().ok()?;
    let day: i64 = date.get(8..10)?.parse().ok()?;
    days_from_civil(year, month, day)?;
    Some((year, month, day))
}

fn run(args: &[String]) -> Result<(), String> {
    if arg_value(args, "--out").is_some() {
        return Err(
            "--out refused: the raw NetCDF granule is the asset; no compiled derivative is written"
                .to_string(),
        );
    }
    let stride = arg_value(args, "--stride")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(32);
    if stride == 0 {
        return Err("--stride carries no positive sampling step".to_string());
    }
    let date = arg_value(args, "--date");
    let (url, anchor) = match date.as_deref() {
        Some(d) => {
            let (year, month, day) = parse_date(d)
                .ok_or_else(|| format!("--date {d} carries no civil day (YYYY-MM-DD)"))?;
            let url = match arg_value(args, "--url") {
                Some(url) => url,
                None => day_url(year, month, day),
            };
            let unix = days_from_civil(year, month, day)
                .ok_or_else(|| format!("--date {d} carries no civil day (YYYY-MM-DD)"))?
                as f64
                * 86_400.0
                + 12.0 * 3_600.0;
            (url, Some(unix))
        }
        None => {
            let url = arg_value(args, "--url")
                .ok_or_else(|| "--date (YYYY-MM-DD) or --url <raw.nc> required".to_string())?;
            (url, None)
        }
    };
    let bytes = fetch(&url).ok_or_else(|| format!("{url}: fetch void"))?;
    let scan = scan_raw(&bytes, anchor, stride, |_| {})
        .map_err(|e| format!("{url}: raw netcdf reads void ({e})"))?;
    if scan.kept == 0 {
        return Err(format!(
            "{url}: no measured cell left the read ({} sampled, 0 kept) — 0 honored",
            scan.sampled
        ));
    }
    eprintln!(
        "{url}: {}x{} grid stride {} — {} SST cells kept from {} sampled; raw NetCDF stays the asset",
        scan.n_lat, scan.n_lon, stride, scan.kept, scan.sampled
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("esacci_sst_compiler: {msg}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_follows_the_cdr_icdr_boundary() {
        assert_eq!(product_of(2000), "CDR3.0");
        assert_eq!(product_of(2021), "CDR3.0");
        assert_eq!(product_of(2022), "ICDR3.0");
        assert_eq!(product_of(2024), "ICDR3.0");
    }

    #[test]
    fn day_url_names_the_measured_daily_file() {
        assert_eq!(
            day_url(2000, 1, 1),
            "https://dap.ceda.ac.uk/neodc/eocis/data/global_and_regional/sea_surface_temperature/CDR_v3/Analysis/L4/v3.0.1/2000/01/01/20000101120000-ESACCI-L4_GHRSST-SSTdepth-OSTIA-GLOB_CDR3.0-v02.0-fv01.0.nc"
        );
        assert!(day_url(2024, 6, 22).ends_with(
            "2024/06/22/20240622120000-ESACCI-L4_GHRSST-SSTdepth-OSTIA-GLOB_ICDR3.0-v02.0-fv01.0.nc"
        ));
    }

    #[test]
    fn parse_date_rejects_a_non_civil_day() {
        assert_eq!(parse_date("2000-01-01"), Some((2000, 1, 1)));
        assert_eq!(parse_date("2000-13-01"), None);
        assert_eq!(parse_date("2000-01-00"), None);
    }

    #[test]
    fn bin_output_is_refused_and_bin_bytes_do_not_parse() {
        let args = vec![
            "--date".to_string(),
            "2000-01-01".to_string(),
            "--out".to_string(),
            "/tmp/esacci_sst_legacy".to_string(),
        ];
        assert!(run(&args).unwrap_err().contains("refused"));
        assert!(
            scan_raw(b"ESS1\0\0\0\0", None, 1, |_| {})
                .unwrap_err()
                .contains("neither NetCDF")
        );
    }
}
