use crate::archivar::geo::{COMP_GIC_1MIN_A, COMP_GIC_A, COMP_IMAGE_DXDT, GeoRec};
use crate::archivar::iaga;
use crate::inflate::inflate;
use crate::lsk::{LeapSeconds, days_from_civil};
use std::collections::HashMap;
use std::path::Path;

pub const GIC_LAT: f64 = 60.6;
pub const GIC_LON: f64 = 25.2;
pub const GIC_ALT: f64 = 0.0;
pub const GIC_FIRST_YEAR: i64 = 1999;
pub const GIC_LAST_YEAR: i64 = 2023;
pub const GIC_BASE: &str = "https://space.fmi.fi/gic/man_ascii";

pub const IMAGE_LAT: f64 = 60.50;
pub const IMAGE_LON: f64 = 24.65;
pub const IMAGE_ALT: f64 = 0.0;
pub const IMAGE_BASE: &str = "https://space.fmi.fi/image/www/data_download.php";
pub const IMAGE_SAMPLE_RATE_S: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GicGrain {
    Hour,
    Minute,
}

impl GicGrain {
    pub fn bucket_s(self) -> f64 {
        match self {
            GicGrain::Hour => 3600.0,
            GicGrain::Minute => 60.0,
        }
    }

    pub fn component(self) -> u32 {
        match self {
            GicGrain::Hour => COMP_GIC_A,
            GicGrain::Minute => COMP_GIC_1MIN_A,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GicCollect {
    pub files: usize,
    pub days: usize,
    pub samples: usize,
}

pub fn gic_year_file(year: i64) -> String {
    if year == GIC_LAST_YEAR {
        "man202301-09.zip".to_string()
    } else {
        format!("man{year}.zip")
    }
}

pub fn gic_year_url(year: i64) -> String {
    format!("{GIC_BASE}/{}", gic_year_file(year))
}

fn le16(d: &[u8], off: usize) -> usize {
    d[off] as usize | (d[off + 1] as usize) << 8
}

fn le32(d: &[u8], off: usize) -> usize {
    d[off] as usize
        | (d[off + 1] as usize) << 8
        | (d[off + 2] as usize) << 16
        | (d[off + 3] as usize) << 24
}

struct ZipEntry {
    name: String,
    method: usize,
    comp_size: usize,
    local_off: usize,
}

fn zip_entries(data: &[u8]) -> Vec<ZipEntry> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 46 <= data.len() {
        if &data[i..i + 4] == b"PK\x01\x02" {
            let method = le16(data, i + 10);
            let comp_size = le32(data, i + 20);
            let name_len = le16(data, i + 28);
            let extra_len = le16(data, i + 30);
            let comment_len = le16(data, i + 32);
            let local_off = le32(data, i + 42);
            if i + 46 + name_len <= data.len() {
                let name = String::from_utf8_lossy(&data[i + 46..i + 46 + name_len]).into_owned();
                out.push(ZipEntry {
                    name,
                    method,
                    comp_size,
                    local_off,
                });
            }
            i += 46 + name_len + extra_len + comment_len;
            continue;
        }
        i += 1;
    }
    out
}

fn entry_body(data: &[u8], e: &ZipEntry) -> Option<Vec<u8>> {
    if e.local_off + 30 > data.len() {
        return None;
    }
    let name_len = le16(data, e.local_off + 26);
    let extra_len = le16(data, e.local_off + 28);
    let start = e.local_off + 30 + name_len + extra_len;
    if start + e.comp_size > data.len() {
        return None;
    }
    let body = &data[start..start + e.comp_size];
    match e.method {
        0 => Some(body.to_vec()),
        8 => inflate(body),
        _ => None,
    }
}

fn date_header(parts: &[&str]) -> Option<(i64, i64, i64)> {
    if parts.len() < 3 {
        return None;
    }
    let year: i64 = parts[0].parse().ok()?;
    let month: i64 = parts[1].parse().ok()?;
    let day: i64 = parts[2].parse().ok()?;
    if (1990..=2030).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day) {
        Some((year, month, day))
    } else {
        None
    }
}

fn collect_gic_day_into(
    text: &str,
    bucket_s: f64,
    buckets: &mut HashMap<i64, (f64, f64, f64)>,
) -> usize {
    let mut current: Option<(i64, i64, i64)> = None;
    let mut seen_content = false;
    let mut samples = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('%') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if !seen_content {
            seen_content = true;
            current = date_header(&parts);
            if current.is_none() {
                return 0;
            }
            continue;
        }
        if let Some(date) = date_header(&parts) {
            current = Some(date);
            continue;
        }
        let Some((year, month, day)) = current else {
            continue;
        };
        if parts.len() != 4 {
            continue;
        }
        let Ok(hh) = parts[0].parse::<i64>() else {
            continue;
        };
        if !(0..=23).contains(&hh) {
            continue;
        }
        let Ok(mm) = parts[1].parse::<i64>() else {
            continue;
        };
        let Ok(ss) = parts[2].parse::<i64>() else {
            continue;
        };
        if !(0..=59).contains(&mm) || !(0..=59).contains(&ss) {
            continue;
        }
        let Ok(v) = parts[3].parse::<f64>() else {
            continue;
        };
        if !v.is_finite() {
            continue;
        }
        let Some(base_days) = days_from_civil(year, month, day) else {
            continue;
        };
        let base = base_days as f64 * 86400.0;
        samples += 1;
        let t = base + hh as f64 * 3600.0 + mm as f64 * 60.0 + ss as f64;
        if bucket_s > 0.0 {
            let bucket = (t / bucket_s).floor() as i64;
            let a = v.abs();
            let cur = buckets
                .entry(bucket)
                .or_insert_with(|| (f64::NEG_INFINITY, 0.0, 0.0));
            if a > cur.0 {
                *cur = (a, v, t);
            }
        } else {
            buckets.insert(t as i64, (v.abs(), v, t));
        }
    }
    samples
}

pub fn parse_gic_day_into(
    text: &str,
    bucket_s: f64,
    buckets: &mut HashMap<i64, (f64, f64, f64)>,
) -> usize {
    collect_gic_day_into(text, bucket_s, buckets)
}

pub fn parse_gic_text_into(
    text: &str,
    bucket_s: f64,
    buckets: &mut HashMap<i64, (f64, f64, f64)>,
) -> (GicCollect, usize) {
    let samples = collect_gic_day_into(text, bucket_s, buckets);
    (
        GicCollect {
            files: 1,
            days: if samples > 0 { 1 } else { 0 },
            samples,
        },
        samples,
    )
}

pub fn parse_gic_zip_into(
    data: &[u8],
    bucket_s: f64,
    buckets: &mut HashMap<i64, (f64, f64, f64)>,
) -> Option<GicCollect> {
    let entries = zip_entries(data);
    if entries.is_empty() {
        return None;
    }
    let mut stats = GicCollect::default();
    for e in &entries {
        if !e.name.ends_with(".txt") {
            continue;
        }
        stats.files += 1;
        let Some(body) = entry_body(data, e) else {
            continue;
        };
        let Some(text) = String::from_utf8(body).ok() else {
            continue;
        };
        let s = collect_gic_day_into(&text, bucket_s, buckets);
        stats.days += 1;
        stats.samples += s;
    }
    Some(stats)
}

fn collect_gic_bytes_into(
    bytes: &[u8],
    bucket_s: f64,
    buckets: &mut HashMap<i64, (f64, f64, f64)>,
) -> Option<GicCollect> {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return parse_gic_zip_into(bytes, bucket_s, buckets);
    }
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    let (stats, _) = parse_gic_text_into(&text, bucket_s, buckets);
    Some(stats)
}

pub fn gic_records_from_buckets(
    buckets: HashMap<i64, (f64, f64, f64)>,
    lsk: &LeapSeconds,
    bucket_s: f64,
    grain: GicGrain,
) -> Vec<GeoRec> {
    let mut records: Vec<GeoRec> = Vec::with_capacity(buckets.len());
    for (_, (_, val, t)) in buckets {
        let Some(tdb) = lsk.unix_to_tdb(t) else {
            continue;
        };
        records.push(GeoRec {
            t: tdb,
            lat: GIC_LAT,
            lon: GIC_LON,
            alt: GIC_ALT,
            freq: 0.0,
            bin_width: if bucket_s > 0.0 { bucket_s } else { 0.0 },
            val,
            comp: grain.component(),
            station: 0,
        });
    }
    records.sort_by(|a, b| a.t.total_cmp(&b.t));
    records
}

pub fn parse_gic_raw_with_lsk(
    bytes: &[u8],
    bucket_s: f64,
    grain: GicGrain,
    lsk: &LeapSeconds,
) -> Option<(Vec<GeoRec>, GicCollect)> {
    let mut buckets: HashMap<i64, (f64, f64, f64)> = HashMap::new();
    let stats = collect_gic_bytes_into(bytes, bucket_s, &mut buckets)?;
    if buckets.is_empty() {
        return None;
    }
    let records = gic_records_from_buckets(buckets, lsk, bucket_s, grain);
    if records.is_empty() {
        return None;
    }
    Some((records, stats))
}

pub fn parse_gic_raw(
    bytes: &[u8],
    bucket_s: f64,
    grain: GicGrain,
) -> Option<(Vec<GeoRec>, GicCollect)> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_gic_raw_with_lsk(bytes, bucket_s, grain, &lsk)
}

fn collect_gic_path_into(
    path: &Path,
    bucket_s: f64,
    buckets: &mut HashMap<i64, (f64, f64, f64)>,
) -> Option<GicCollect> {
    if path.is_dir() {
        let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(path)
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file())
            .collect();
        entries.sort();
        if entries.is_empty() {
            return None;
        }
        let mut total = GicCollect::default();
        let mut any = false;
        for entry in entries {
            let bytes = std::fs::read(&entry).ok()?;
            if let Some(stats) = collect_gic_bytes_into(&bytes, bucket_s, buckets) {
                total.files += stats.files;
                total.days += stats.days;
                total.samples += stats.samples;
                any = true;
            }
        }
        if any { Some(total) } else { None }
    } else {
        let bytes = std::fs::read(path).ok()?;
        collect_gic_bytes_into(&bytes, bucket_s, buckets)
    }
}

pub fn parse_gic_path_with_lsk(
    path: &Path,
    bucket_s: f64,
    grain: GicGrain,
    lsk: &LeapSeconds,
) -> Option<(Vec<GeoRec>, GicCollect)> {
    let mut buckets: HashMap<i64, (f64, f64, f64)> = HashMap::new();
    let stats = collect_gic_path_into(path, bucket_s, &mut buckets)?;
    if buckets.is_empty() {
        return None;
    }
    let records = gic_records_from_buckets(buckets, lsk, bucket_s, grain);
    if records.is_empty() {
        return None;
    }
    Some((records, stats))
}

pub fn parse_gic_path(
    path: &Path,
    bucket_s: f64,
    grain: GicGrain,
) -> Option<(Vec<GeoRec>, GicCollect)> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_gic_path_with_lsk(path, bucket_s, grain, &lsk)
}

pub fn parse_gic_grain_path(
    path: &Path,
    grain: GicGrain,
) -> Option<(Vec<GeoRec>, GicCollect)> {
    parse_gic_path(path, grain.bucket_s(), grain)
}

fn image_data_line(parts: &[&str]) -> Option<(i64, i64, i64, i64, i64, i64)> {
    if parts.len() < 9 {
        return None;
    }
    let year: i64 = parts[0].parse().ok()?;
    if !(1982..=2100).contains(&year) {
        return None;
    }
    let month: i64 = parts[1].parse().ok()?;
    let day: i64 = parts[2].parse().ok()?;
    let hh: i64 = parts[3].parse().ok()?;
    let mm: i64 = parts[4].parse().ok()?;
    let ss: i64 = parts[5].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) || !(0..=60).contains(&ss) {
        return None;
    }
    Some((year, month, day, hh, mm, ss))
}

pub fn collect_image_text(
    text: &str,
    sample_rate: f64,
    out: &mut Vec<(f64, f64, f64)>,
    prev: &mut Option<(f64, f64)>,
) -> usize {
    let mut samples = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let Some((year, month, day, hh, mm, ss)) = image_data_line(&parts) else {
            continue;
        };
        let Some(base_days) = days_from_civil(year, month, day) else {
            continue;
        };
        let Ok(x) = parts[6].parse::<f64>() else {
            continue;
        };
        if !x.is_finite() {
            continue;
        }
        let t = base_days as f64 * 86400.0
            + hh as f64 * 3600.0
            + mm as f64 * 60.0
            + ss as f64;
        if let Some((pt, px)) = *prev {
            let dt = t - pt;
            if (dt - sample_rate).abs() <= 1.0 {
                out.push((t, -(x - px), dt));
            }
        }
        *prev = Some((t, x));
        samples += 1;
    }
    samples
}

pub fn parse_image_text(text: &str, sample_rate: f64) -> (usize, Vec<(f64, f64, f64)>) {
    let mut out = Vec::new();
    let mut prev = None;
    let samples = collect_image_text(text, sample_rate, &mut out, &mut prev);
    (samples, out)
}

fn is_iaga_text(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("Format") && l.contains("IAGA-2002")
    }) || text.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("DATE") && t.split_whitespace().nth(1) == Some("TIME")
    })
}

fn image_records_from_unix(
    samples: Vec<(f64, f64, f64)>,
    lsk: &LeapSeconds,
) -> Vec<GeoRec> {
    let mut records: Vec<GeoRec> = Vec::with_capacity(samples.len());
    for (t, val, dt) in samples {
        let Some(tdb) = lsk.unix_to_tdb(t) else {
            continue;
        };
        records.push(GeoRec {
            t: tdb,
            lat: IMAGE_LAT,
            lon: IMAGE_LON,
            alt: IMAGE_ALT,
            freq: 0.0,
            bin_width: dt,
            val,
            comp: COMP_IMAGE_DXDT,
            station: 0,
        });
    }
    records.sort_by(|a, b| a.t.total_cmp(&b.t));
    records.dedup_by(|a, b| a.t == b.t);
    records
}

fn parse_image_iaga(
    text: &str,
    sample_rate: f64,
    lsk: &LeapSeconds,
) -> Option<(usize, Vec<GeoRec>)> {
    let file = iaga::parse_text(text, lsk)?;
    let x_pos = file
        .comps
        .iter()
        .position(|c| *c == crate::archivar::geo::COMP_IAGA_X)?;
    let mut records: Vec<GeoRec> = Vec::new();
    let mut prev: Option<(f64, f64)> = None;
    let mut samples = 0usize;
    for sample in &file.samples {
        let Some(x) = sample.values.get(x_pos).copied().flatten() else {
            continue;
        };
        if !x.is_finite() {
            continue;
        }
        samples += 1;
        if let Some((pt, px)) = prev {
            let dt = sample.t - pt;
            if (dt - sample_rate).abs() <= 1.0 {
                records.push(GeoRec {
                    t: sample.t,
                    lat: IMAGE_LAT,
                    lon: IMAGE_LON,
                    alt: IMAGE_ALT,
                    freq: 0.0,
                    bin_width: dt,
                    val: -(x - px),
                    comp: COMP_IMAGE_DXDT,
                    station: 0,
                });
            }
        }
        prev = Some((sample.t, x));
    }
    records.sort_by(|a, b| a.t.total_cmp(&b.t));
    records.dedup_by(|a, b| a.t == b.t);
    Some((samples, records))
}

pub fn parse_image_raw_with_lsk(
    bytes: &[u8],
    sample_rate: f64,
    lsk: &LeapSeconds,
) -> Option<(usize, Vec<GeoRec>)> {
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    if is_iaga_text(&text) {
        let (samples, records) = parse_image_iaga(&text, sample_rate, lsk)?;
        if records.is_empty() {
            return None;
        }
        Some((samples, records))
    } else {
        let (samples, out) = parse_image_text(&text, sample_rate);
        let records = image_records_from_unix(out, lsk);
        if records.is_empty() {
            return None;
        }
        Some((samples, records))
    }
}

pub fn parse_image_raw(
    bytes: &[u8],
    sample_rate: f64,
) -> Option<(usize, Vec<GeoRec>)> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_image_raw_with_lsk(bytes, sample_rate, &lsk)
}

pub fn parse_image_path(
    path: &Path,
    sample_rate: f64,
) -> Option<(usize, Vec<GeoRec>)> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_image_path_with_lsk(path, sample_rate, &lsk)
}

pub fn parse_image_path_with_lsk(
    path: &Path,
    sample_rate: f64,
    lsk: &LeapSeconds,
) -> Option<(usize, Vec<GeoRec>)> {
    if path.is_dir() {
        let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(path)
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_file())
            .collect();
        entries.sort();
        if entries.is_empty() {
            return None;
        }
        let mut all = Vec::new();
        let mut samples = 0usize;
        let mut any = false;
        for entry in entries {
            let bytes = std::fs::read(&entry).ok()?;
            if let Some((s, recs)) = parse_image_raw_with_lsk(&bytes, sample_rate, lsk) {
                samples += s;
                all.extend(recs);
                any = true;
            }
        }
        if !any {
            return None;
        }
        all.sort_by(|a, b| a.t.total_cmp(&b.t));
        all.dedup_by(|a, b| a.t == b.t);
        Some((samples, all))
    } else {
        let bytes = std::fs::read(path).ok()?;
        parse_image_raw_with_lsk(&bytes, sample_rate, lsk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIC_DAY: &str = "\
% measured man_ascii day
2023 10 01
00 00 00 1.5
00 00 01 -4.25
00 00 02 3.0
00 00 03 99999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999
24 00 00 9.0
00 60 00 9.0
00 00 00.5 2.0
";

    fn embedded() -> LeapSeconds {
        crate::archivar::embedded_lsk().expect("embedded naif0012 parses")
    }

    #[test]
    fn gic_day_keeps_seconds_units_and_tdb_axis() {
        let lsk = embedded();
        let (records, stats) = parse_gic_raw(GIC_DAY.as_bytes(), 0.0, GicGrain::Hour).unwrap();
        assert_eq!(stats.samples, 3);
        assert_eq!(records.len(), 3);
        let base = days_from_civil(2023, 10, 1).unwrap() as f64 * 86400.0;
        let t0 = lsk.unix_to_tdb(base).unwrap();
        assert!((records[0].t - t0).abs() < 1e-6);
        assert_eq!(records[0].val, 1.5);
        assert_eq!(records[1].val, -4.25);
        assert_eq!(records[2].val, 3.0);
        assert_eq!(records[0].lat, GIC_LAT);
        assert_eq!(records[0].lon, GIC_LON);
        assert_eq!(records[0].comp, COMP_GIC_A);
        assert_eq!(records[0].bin_width, 0.0);
        assert_eq!(records[1].t - records[0].t, 1.0);
    }

    #[test]
    fn gic_hour_bucket_keeps_signed_value_of_largest_magnitude() {
        let (records, _) =
            parse_gic_raw(GIC_DAY.as_bytes(), 3600.0, GicGrain::Hour).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].val, -4.25);
        assert_eq!(records[0].bin_width, 3600.0);
        let base = days_from_civil(2023, 10, 1).unwrap() as f64 * 86400.0;
        let lsk = embedded();
        assert!((records[0].t - lsk.unix_to_tdb(base + 1.0).unwrap()).abs() < 1e-6);
    }

    #[test]
    fn gic_minute_bucket_keeps_the_peak_and_component() {
        let (records, _) =
            parse_gic_raw(GIC_DAY.as_bytes(), 60.0, GicGrain::Minute).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].val, -4.25);
        assert_eq!(records[0].comp, COMP_GIC_1MIN_A);
        assert_eq!(records[0].bin_width, 60.0);
    }

    #[test]
    fn gic_day_without_a_date_header_yields_nothing() {
        let mut buckets = HashMap::new();
        assert_eq!(
            parse_gic_day_into("00 00 00 1.0\n", 3600.0, &mut buckets),
            0
        );
        assert!(buckets.is_empty());
    }

    #[test]
    fn gic_zip_reads_stored_daily_members() {
        let zip = stored_zip("20231001.txt", GIC_DAY.as_bytes());
        let (records, stats) =
            parse_gic_raw(&zip, 3600.0, GicGrain::Hour).unwrap();
        assert_eq!(stats.files, 1);
        assert_eq!(stats.days, 1);
        assert_eq!(stats.samples, 3);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].val, -4.25);
    }

    #[test]
    fn image_text2_differences_north_component_in_nt() {
        let lsk = embedded();
        let text = "\
2023 10 29 00 00 00 100.0 0 0 0
2023 10 29 00 00 10 90.0 0 0 0
2023 10 29 00 01 00 50.0 0 0 0
2023 10 29 00 01 10 52.5 0 0 0
";
        let (samples, records) =
            parse_image_raw_with_lsk(text.as_bytes(), 10.0, &lsk).unwrap();
        assert_eq!(samples, 4);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].val, 10.0);
        assert_eq!(records[0].bin_width, 10.0);
        assert!((records[0].val - (-(90.0 - 100.0))).abs() < 1e-12);
        assert_eq!(records[1].val, -2.5);
        assert_eq!(records[0].comp, COMP_IMAGE_DXDT);
        let base = days_from_civil(2023, 10, 29).unwrap() as f64 * 86400.0;
        let t1 = lsk.unix_to_tdb(base + 10.0).unwrap();
        assert!((records[0].t - t1).abs() < 1e-6);
    }

    #[test]
    fn image_iaga_differences_nur_x_without_99999_values() {
        let lsk = embedded();
        let iaga = "\
 Format                 IAGA-2002                                    |
 Source of Data         FMI                                          |
 Station Name           Nurmijarvi                                   |
 IAGA CODE              NUR                                          |
 Geodetic Latitude      60.50                                        |
 Geodetic Longitude     24.65                                        |
 Elevation              108.0                                        |
 Reported               X                                            |
DATE       TIME         DOY     NURX
2023-10-29 00:00:00.000 302     100.0
2023-10-29 00:00:10.000 302     90.0
2023-10-29 00:00:20.000 302     99999.00
2023-10-29 00:00:30.000 302     82.5
";
        let (samples, records) =
            parse_image_raw_with_lsk(iaga.as_bytes(), 10.0, &lsk).unwrap();
        assert_eq!(samples, 3);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].val, 10.0);
        assert_eq!(records[0].bin_width, 10.0);
        assert_eq!(records[1].val, 7.5);
        assert_eq!(records[1].bin_width, 20.0);
        assert_eq!(records[0].comp, COMP_IMAGE_DXDT);
        let t0 = lsk.unix_to_tdb(
            days_from_civil(2023, 10, 29).unwrap() as f64 * 86400.0 + 10.0,
        )
        .unwrap();
        assert!((records[0].t - t0).abs() < 1e-6);
    }

    fn stored_zip(name: &str, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let local_off = 0usize;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"PK\x01\x02");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(local_off as u32).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out
    }
}
