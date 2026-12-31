use omegaflow::archivar::hdf5::{Hdf5Attribute, Hdf5File, decode_numeric};
use omegaflow::archivar::sha256::sha256_hex;
use std::path::Path;
use std::process::Command;

const HDF5_MAGIC: [u8; 8] = [0x89, b'H', b'D', b'F', 0x0d, 0x0a, 0x1a, 0x0a];
const ATTRIBUTION: &str = "Source: MeteoSwiss";
const LICENSE_URL: &str = "https://creativecommons.org/licenses/by/4.0/";
const TERMS_URL: &str = "https://opendatadocs.meteoswiss.ch/general/terms-of-use";
const DOC_URL: &str =
    "https://opendatadocs.meteoswiss.ch/d-radar-data/d1-precipitation-radar-products";
const STAC_URL: &str =
    "https://data.geo.admin.ch/api/stac/v1/collections/ch.meteoschweiz.ogd-radar-precip";

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .arg("-sSLf")
        .arg("--retry")
        .arg("2")
        .arg("--max-time")
        .arg("120")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        eprintln!(
            "meteoswiss_radar: fetch {url} returned ({}) — {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn read_source(source: &str) -> Result<Vec<u8>, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        fetch(source).ok_or_else(|| format!("{source}: fetch void — the granule stays pending"))
    } else {
        std::fs::read(source).map_err(|e| format!("{source}: read void ({e})"))
    }
}

fn attr_text(a: &Hdf5Attribute) -> Option<String> {
    if a.datatype.class != 3 {
        return None;
    }
    let end = a.data.iter().position(|&b| b == 0).unwrap_or(a.data.len());
    let text = std::str::from_utf8(a.data.get(..end)?).ok()?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn number_at(data: &[u8], dt: &omegaflow::archivar::hdf5::Hdf5Datatype) -> Option<f64> {
    decode_numeric(data, 0, dt).ok()
}

fn attr_number(file: &Hdf5File<'_>, group: &str, name: &str) -> Option<f64> {
    let attr = file.attribute(group, name)?;
    number_at(&attr.data, &attr.datatype)
}

fn attr_string(file: &Hdf5File<'_>, group: &str, name: &str) -> Option<String> {
    file.attribute(group, name).and_then(attr_text)
}

fn required_text(file: &Hdf5File<'_>, group: &str, name: &str) -> Result<String, String> {
    attr_string(file, group, name).ok_or_else(|| format!("{group}: attribute {name} absent"))
}

fn required_number(file: &Hdf5File<'_>, group: &str, name: &str) -> Result<f64, String> {
    attr_number(file, group, name).ok_or_else(|| format!("{group}: attribute {name} absent"))
}

fn odim_time(date: &str, time: &str) -> Result<String, String> {
    if date.len() != 8 || time.len() != 6 {
        return Err(format!("ODIM time {date} {time} is not YYYYMMDD HHMMSS"));
    }
    if !date.bytes().all(|b| b.is_ascii_digit()) || !time.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("ODIM time {date} {time} carries non-digits"));
    }
    Ok(format!(
        "{}-{}-{}T{}:{}:{}Z",
        &date[0..4],
        &date[4..6],
        &date[6..8],
        &time[0..2],
        &time[2..4],
        &time[4..6]
    ))
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn json_str(text: &str) -> String {
    format!("\"{}\"", json_escape(text))
}

fn finite_num(v: f64) -> String {
    if v.is_finite() {
        format!("{v:.12}")
    } else {
        "null".to_string()
    }
}

struct GridStats {
    cells: usize,
    measured: usize,
    nodata: usize,
    undetect: usize,
    min: f64,
    max: f64,
    mean: f64,
    positive: usize,
}

fn grid_stats(values: &[f64], undetect: f64) -> GridStats {
    let mut measured = 0usize;
    let mut nodata = 0usize;
    let mut undetect_count = 0usize;
    let mut positive = 0usize;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0f64;
    for &v in values {
        if !v.is_finite() {
            nodata += 1;
            continue;
        }
        measured += 1;
        if v == undetect {
            undetect_count += 1;
        }
        if v > undetect {
            positive += 1;
        }
        if v < min {
            min = v;
        }
        if v > max {
            max = v;
        }
        sum += v;
    }
    GridStats {
        cells: values.len(),
        measured,
        nodata,
        undetect: undetect_count,
        min: if measured > 0 { min } else { f64::NAN },
        max: if measured > 0 { max } else { f64::NAN },
        mean: if measured > 0 {
            sum / measured as f64
        } else {
            f64::NAN
        },
        positive,
    }
}

fn ensure_parent(out: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create {} void: {e}", parent.display()))?;
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let source = arg_value(args, "--input")
        .ok_or_else(|| "--input <file.h5|url> is required".to_string())?;
    let out = arg_value(args, "--out").ok_or_else(|| "--out <json> is required".to_string())?;
    let grid_out = arg_value(args, "--grid-out");
    let bytes = read_source(&source)?;
    if bytes.len() < 8 || bytes[..8] != HDF5_MAGIC {
        return Err(format!(
            "{source}: carries no HDF5 magic ({} B) — the granule stays pending",
            bytes.len()
        ));
    }
    let file = Hdf5File::parse(&bytes).map_err(|e| format!("{source}: hdf5 void ({e:?})"))?;
    let conventions = required_text(&file, "", "Conventions")?;
    if !conventions.starts_with("ODIM_H5/") {
        return Err(format!(
            "{source}: Conventions {conventions:?} is not ODIM_H5 — the granule stays pending"
        ));
    }
    let object = required_text(&file, "what", "object")?;
    if object != "COMP" {
        return Err(format!(
            "{source}: /what object {object:?} is not a composite (COMP)"
        ));
    }
    let what_source = required_text(&file, "what", "source")?;
    if !what_source.to_ascii_lowercase().contains("meteoswiss") {
        return Err(format!(
            "{source}: /what source {what_source:?} does not name MeteoSwiss"
        ));
    }
    let quantity = required_text(&file, "dataset1/data1/what", "quantity")?;
    let unit = required_text(&file, "dataset1/data1/what", "unit")?;
    if quantity != "RATE" || unit != "mm/h" {
        return Err(format!(
            "{source}: data1 quantity {quantity:?} unit {unit:?} is not the PRECIP RATE mm/h product"
        ));
    }
    let prodname = required_text(&file, "dataset1/what", "prodname")?;
    let pid = required_text(&file, "what", "pid")?;
    let date = required_text(&file, "what", "date")?;
    let time = required_text(&file, "what", "time")?;
    let result_time = odim_time(&date, &time)?;
    let start_time = match (
        attr_string(&file, "dataset1/what", "startdate"),
        attr_string(&file, "dataset1/what", "starttime"),
    ) {
        (Some(d), Some(t)) => Some(odim_time(&d, &t)?),
        _ => None,
    };
    let end_time = match (
        attr_string(&file, "dataset1/what", "enddate"),
        attr_string(&file, "dataset1/what", "endtime"),
    ) {
        (Some(d), Some(t)) => Some(odim_time(&d, &t)?),
        _ => None,
    };

    let xsize = required_number(&file, "where", "xsize")?;
    let ysize = required_number(&file, "where", "ysize")?;
    if xsize <= 0.0 || ysize <= 0.0 || xsize.fract() != 0.0 || ysize.fract() != 0.0 {
        return Err(format!(
            "{source}: /where xsize {xsize} ysize {ysize} are not positive integers"
        ));
    }
    let xscale = required_number(&file, "where", "xscale")?;
    let yscale = required_number(&file, "where", "yscale")?;
    let projdef = required_text(&file, "where", "projdef")?;

    let data_path = "dataset1/data1/data";
    let dims = file
        .dims(data_path)
        .ok_or_else(|| format!("{source}: {data_path} dims absent"))?;
    if dims.len() != 2 || dims[0] != ysize as u64 || dims[1] != xsize as u64 {
        return Err(format!(
            "{source}: {data_path} dims {dims:?} do not match /where ysize {ysize} xsize {xsize}"
        ));
    }
    let gain = required_number(&file, "dataset1/data1/what", "gain")?;
    let offset = required_number(&file, "dataset1/data1/what", "offset")?;
    if !gain.is_finite() || gain == 0.0 || !offset.is_finite() {
        return Err(format!(
            "{source}: gain {gain} offset {offset} are not a finite ODIM gain/offset"
        ));
    }
    let undetect = required_number(&file, "dataset1/data1/what", "undetect")?;
    let raw = file
        .read_f64_dataset(data_path)
        .map_err(|e| format!("{data_path}: read void ({e:?})"))?;
    let expected = (ysize as usize) * (xsize as usize);
    if raw.len() != expected {
        return Err(format!(
            "{data_path}: {} values against {expected} cells — the grid stays unwritten",
            raw.len()
        ));
    }
    let values: Vec<f64> = raw
        .into_iter()
        .map(|v| {
            if v.is_finite() {
                v * gain + offset
            } else {
                f64::NAN
            }
        })
        .collect();
    let stats = grid_stats(&values, undetect * gain + offset);

    let mut grid_note = String::new();
    if let Some(path) = grid_out.as_deref() {
        let mut grid_bytes = Vec::with_capacity(values.len() * 4);
        for v in &values {
            grid_bytes.extend_from_slice(&(*v as f32).to_le_bytes());
        }
        ensure_parent(path)?;
        std::fs::write(path, &grid_bytes).map_err(|e| format!("write {path} void: {e}"))?;
        let sha = sha256_hex(&grid_bytes);
        grid_note = format!(
            ",\n  \"grid\": {{\"path\": {}, \"format\": \"f32le_row_major\", \"bytes\": {}, \"sha256\": {}, \"nodata\": \"NaN\"}}",
            json_str(path),
            grid_bytes.len(),
            json_str(&sha)
        );
    }

    let mut json = String::new();
    json.push_str("{\n");
    json.push_str("  \"schema\": \"omegaflow.meteoswiss_radar/1\",\n");
    json.push_str(&format!("  \"source\": {},\n", json_str(&source)));
    json.push_str(&format!("  \"bytes\": {},\n", bytes.len()));
    json.push_str(&format!(
        "  \"sha256\": {},\n",
        json_str(&sha256_hex(&bytes))
    ));
    json.push_str(&format!("  \"conventions\": {},\n", json_str(&conventions)));
    json.push_str(&format!("  \"producer\": {},\n", json_str(&what_source)));
    json.push_str(&format!("  \"pid\": {},\n", json_str(&pid)));
    json.push_str(&format!("  \"prodname\": {},\n", json_str(&prodname)));
    json.push_str(&format!("  \"quantity\": {},\n", json_str(&quantity)));
    json.push_str(&format!("  \"unit\": {},\n", json_str(&unit)));
    json.push_str(&format!(
        "  \"result_time_utc\": {},\n",
        json_str(&result_time)
    ));
    json.push_str(&format!(
        "  \"start_time_utc\": {},\n",
        match &start_time {
            Some(t) => json_str(t),
            None => "null".to_string(),
        }
    ));
    json.push_str(&format!(
        "  \"end_time_utc\": {},\n",
        match &end_time {
            Some(t) => json_str(t),
            None => "null".to_string(),
        }
    ));
    json.push_str("  \"grid_shape\": [");
    json.push_str(&format!("{}, {}", ysize as u64, xsize as u64));
    json.push_str("],\n");
    json.push_str(&format!("  \"xscale_m\": {},\n", finite_num(xscale)));
    json.push_str(&format!("  \"yscale_m\": {},\n", finite_num(yscale)));
    json.push_str(&format!("  \"crs\": \"EPSG:2056\",\n"));
    json.push_str(&format!("  \"projdef\": {},\n", json_str(&projdef)));
    for name in [
        "LL_lon", "LL_lat", "UL_lon", "UL_lat", "UR_lon", "UR_lat", "LR_lon", "LR_lat",
    ] {
        if let Some(v) = attr_number(&file, "where", name) {
            json.push_str(&format!("  \"{name}\": {},\n", finite_num(v)));
        }
    }
    json.push_str(&format!("  \"gain\": {},\n", finite_num(gain)));
    json.push_str(&format!("  \"offset\": {},\n", finite_num(offset)));
    json.push_str(&format!("  \"undetect\": {},\n", finite_num(undetect)));
    json.push_str(&format!(
        "  \"stats\": {{\"cells\": {}, \"measured\": {}, \"nodata\": {}, \"undetect\": {}, \"positive\": {}, \"min\": {}, \"max\": {}, \"mean\": {}}},\n",
        stats.cells,
        stats.measured,
        stats.nodata,
        stats.undetect,
        stats.positive,
        finite_num(stats.min),
        finite_num(stats.max),
        finite_num(stats.mean)
    ));
    json.push_str(&format!("  \"attribution\": {},\n", json_str(ATTRIBUTION)));
    json.push_str(&format!(
        "  \"license\": {{\"spdx\": \"CC-BY-4.0\", \"stac\": \"CC-BY\", \"url\": {}, \"terms\": {}, \"documentation\": {}, \"stac_collection\": {}}}",
        json_str(LICENSE_URL),
        json_str(TERMS_URL),
        json_str(DOC_URL),
        json_str(STAC_URL)
    ));
    json.push_str(&grid_note);
    json.push_str("\n}\n");

    ensure_parent(&out)?;
    std::fs::write(&out, json.as_bytes()).map_err(|e| format!("write {out} void: {e}"))?;
    println!(
        "meteoswiss_radar: {} cells {}x{} measured {} nodata {} undetect {} min {} max {} mm/h -> {out}",
        stats.cells,
        ysize as u64,
        xsize as u64,
        stats.measured,
        stats.nodata,
        stats.undetect,
        finite_num(stats.min),
        finite_num(stats.max)
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!(
            "usage: meteoswiss_radar_compiler --input <file.h5|url> --out <json> [--grid-out <f32le.bin>]"
        );
        eprintln!("  reads a MeteoSwiss OGD radar PRECIP RZC ODIM_H5 granule");
        eprintln!(
            "  source: https://data.geo.admin.ch/api/stac/v1/collections/ch.meteoschweiz.ogd-radar-precip"
        );
        eprintln!("  attribution: Source: MeteoSwiss; license: CC BY 4.0 (OGD)");
        std::process::exit(1);
    }
    if let Err(msg) = run(&args) {
        eprintln!("meteoswiss_radar_compiler: {msg}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odim_time_formats_utc() {
        assert_eq!(
            odim_time("20261219", "235500").unwrap(),
            "2026-12-19T23:55:00Z"
        );
        assert!(odim_time("2026121", "235500").is_err());
        assert!(odim_time("20261219", "23550x").is_err());
    }

    #[test]
    fn stats_keep_nodata_and_undetect_separate() {
        let values = [f64::NAN, 0.0, 0.5, 2.0];
        let s = grid_stats(&values, 0.0);
        assert_eq!(s.cells, 4);
        assert_eq!(s.measured, 3);
        assert_eq!(s.nodata, 1);
        assert_eq!(s.undetect, 1);
        assert_eq!(s.positive, 2);
        assert_eq!(s.min, 0.0);
        assert_eq!(s.max, 2.0);
        assert!((s.mean - 0.8333333333333334).abs() < 1e-12);
    }

    #[test]
    fn json_escape_keeps_quotes_and_backslashes() {
        assert_eq!(json_escape("a\"b\\c\n"), "a\\\"b\\\\c\\n");
        assert_eq!(json_str("x"), "\"x\"");
    }
}
