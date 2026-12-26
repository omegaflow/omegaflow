use omegaflow::archivar::esacci_sst::scan_raw;
use omegaflow::archivar::extract::geo_series_component_name;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::lsk::days_from_civil;
use std::collections::BTreeSet;

const FORMAT: &str = "esacci_sst_l4_cdr3";
const BASE: &str = "https://dap.ceda.ac.uk/neodc/eocis/data/global_and_regional/sea_surface_temperature/CDR_v3/Analysis/L4/v3.0.1";
const DEFAULT_URL: &str = "https://dap.ceda.ac.uk/neodc/eocis/data/global_and_regional/sea_surface_temperature/CDR_v3/Analysis/L4/v3.0.1/2000/01/01/20000101120000-ESACCI-L4_GHRSST-SSTdepth-OSTIA-GLOB_CDR3.0-v02.0-fv01.0.nc";

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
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

fn fetch(url: &str) -> Option<Vec<u8>> {
    omegaflow::archivar::fetch_asset_bytes(url)
}

struct Summary {
    records: usize,
    t_min: f64,
    t_max: f64,
    lat_min: f64,
    lat_max: f64,
    lon_min: f64,
    lon_max: f64,
    val_min: f64,
    val_max: f64,
    val_sum: f64,
    finite: usize,
    nan: usize,
    infinite: usize,
    comps: BTreeSet<u32>,
    ranges_seen: bool,
}

impl Summary {
    fn new() -> Self {
        Summary {
            records: 0,
            t_min: f64::INFINITY,
            t_max: f64::NEG_INFINITY,
            lat_min: f64::INFINITY,
            lat_max: f64::NEG_INFINITY,
            lon_min: f64::INFINITY,
            lon_max: f64::NEG_INFINITY,
            val_min: f64::INFINITY,
            val_max: f64::NEG_INFINITY,
            val_sum: 0.0,
            finite: 0,
            nan: 0,
            infinite: 0,
            comps: BTreeSet::new(),
            ranges_seen: false,
        }
    }

    fn push(&mut self, rec: omegaflow::archivar::geo::GeoRec) {
        self.records += 1;
        self.comps.insert(rec.comp);
        if !self.ranges_seen {
            self.ranges_seen = true;
            self.t_min = rec.t;
            self.t_max = rec.t;
            self.lat_min = rec.lat;
            self.lat_max = rec.lat;
            self.lon_min = rec.lon;
            self.lon_max = rec.lon;
            self.val_min = f64::INFINITY;
            self.val_max = f64::NEG_INFINITY;
        } else {
            self.t_min = self.t_min.min(rec.t);
            self.t_max = self.t_max.max(rec.t);
            self.lat_min = self.lat_min.min(rec.lat);
            self.lat_max = self.lat_max.max(rec.lat);
            self.lon_min = self.lon_min.min(rec.lon);
            self.lon_max = self.lon_max.max(rec.lon);
        }
        if rec.val.is_nan() {
            self.nan += 1;
        } else if rec.val.is_infinite() {
            self.infinite += 1;
        } else {
            self.finite += 1;
            self.val_sum += rec.val;
            self.val_min = self.val_min.min(rec.val);
            self.val_max = self.val_max.max(rec.val);
        }
    }

    fn print_ranges(&self) {
        if self.ranges_seen {
            println!("t {} {}", self.t_min, self.t_max);
            println!("lat {} {}", self.lat_min, self.lat_max);
            println!("lon {} {}", self.lon_min, self.lon_max);
        } else {
            println!("t absent");
            println!("lat absent");
            println!("lon absent");
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = arg_value(&args, "--file");
    let date = arg_value(&args, "--date");
    let (url, anchor) = match date.as_deref() {
        Some(d) => {
            let (year, month, day) =
                parse_date(d).ok_or_else(|| format!("--date {d} carries no civil day"))?;
            let url = match arg_value(&args, "--url") {
                Some(url) => url,
                None => day_url(year, month, day),
            };
            let unix = days_from_civil(year, month, day)
                .ok_or_else(|| format!("--date {d} carries no civil day"))?
                as f64
                * 86_400.0
                + 12.0 * 3_600.0;
            (url, Some(unix))
        }
        None => (
            match arg_value(&args, "--url") {
                Some(url) => url,
                None => DEFAULT_URL.to_string(),
            },
            None,
        ),
    };
    let stride = match arg_value(&args, "--stride") {
        Some(v) => v
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("--stride {v} carries no positive step"))?,
        None => 1,
    };

    let bytes = match &file {
        Some(path) => match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => return Err(format!("asset {path}: {:?}", e.kind())),
        },
        None => fetch(&url).ok_or_else(|| format!("asset {url}: fetch void"))?,
    };
    let source = match &file {
        Some(path) => path.clone(),
        None => url.clone(),
    };

    let mut summary = Summary::new();
    let scan = scan_raw(&bytes, anchor, stride, |rec| summary.push(rec))
        .map_err(|e| format!("asset {source}: raw netcdf reads void ({e})"))?;

    println!("bytes {}", bytes.len());
    println!("sha256 {}", sha256_hex(&bytes));
    println!("sampled {}", scan.sampled);
    println!("records {}", summary.records);
    for comp in &summary.comps {
        match geo_series_component_name(FORMAT, *comp) {
            Some(name) => println!("component {name}"),
            None => println!("component comp {comp} unnamed"),
        }
    }
    summary.print_ranges();
    if summary.finite > 0 {
        println!(
            "val {} {} {} finite {}/{}",
            summary.val_min,
            summary.val_max,
            summary.val_sum / summary.finite as f64,
            summary.finite,
            summary.records
        );
    } else {
        println!("val absent finite 0/{}", summary.records);
    }
    println!("nan {}", summary.nan);
    if summary.infinite > 0 {
        println!("infinite {}", summary.infinite);
    }
    if summary.records == 0 {
        return Err(format!(
            "asset {source}: no measured cell left the read ({} sampled)",
            scan.sampled
        ));
    }
    Ok(())
}

fn main() {
    if let Err(msg) = run() {
        eprintln!("esacci_sst_read: {msg}");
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
    fn default_url_is_the_raw_netcdf_granule() {
        assert!(DEFAULT_URL.ends_with(
            "2000/01/01/20000101120000-ESACCI-L4_GHRSST-SSTdepth-OSTIA-GLOB_CDR3.0-v02.0-fv01.0.nc"
        ));
        assert_eq!(
            day_url(2024, 6, 22),
            format!(
                "{BASE}/2024/06/22/20240622120000-ESACCI-L4_GHRSST-SSTdepth-OSTIA-GLOB_ICDR3.0-v02.0-fv01.0.nc"
            )
        );
    }

    #[test]
    fn parse_date_rejects_a_non_civil_day() {
        assert_eq!(parse_date("2000-01-01"), Some((2000, 1, 1)));
        assert_eq!(parse_date("2000-13-01"), None);
        assert_eq!(parse_date("2000-01-00"), None);
    }
}
