use std::fs;
use std::path::Path;
use std::sync::Arc;

use omegaflow::archivar::fits::{FitsHeader, FitsImage};
use serde_json::json;
use zarrs::array::codec::GzipCodec;
use zarrs::array::{ArraySubset, ZARR_NAN_F64, data_type};
use zarrs::filesystem::FilesystemStore;
use zarrs::group::GroupBuilder;

struct Frame {
    path: String,
    mjd_utc: f64,
    object: Option<String>,
}

fn julian_day(year: i64, month: u32, day: u32, hour: f64) -> f64 {
    let (y, m) = if month <= 2 {
        (year - 1, month as i64 + 12)
    } else {
        (year, month as i64)
    };
    let a = (y as f64 / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (y as f64 + 4716.0)).floor() + (30.6001 * (m as f64 + 1.0)).floor() + day as f64
        + b
        - 1524.5
        + hour / 24.0
}

fn mjd_from_date_obs(text: &str) -> Option<f64> {
    let (date, hour) = text.split_once(',')?;
    let parts: Vec<&str> = date.trim().split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let month: u32 = parts[0].trim().parse().ok()?;
    let day: u32 = parts[1].trim().parse().ok()?;
    let yy: i64 = parts[2].trim().parse().ok()?;
    let year = if yy < 100 { 1900 + yy } else { yy };
    let hour: f64 = hour.trim().parse().ok()?;
    Some(julian_day(year, month, day, hour) - 2_400_000.5)
}

fn read_frame(path: &Path) -> Result<Frame, Box<dyn std::error::Error>> {
    let buf = fs::read(path)?;
    let (header, _) = FitsHeader::parse(&buf, 0).ok_or("primary header void")?;
    let date = header.str_unescaped("DATE-OBS").ok_or("DATE-OBS absent")?;
    let mjd_utc = mjd_from_date_obs(&date).ok_or_else(|| format!("DATE-OBS {date} unread"))?;
    Ok(Frame {
        path: path.to_string_lossy().to_string(),
        mjd_utc,
        object: header.str_unescaped("OBJECT"),
    })
}

fn plane(
    path: &str,
    width: usize,
    height: usize,
) -> Result<(Vec<f64>, usize), Box<dyn std::error::Error>> {
    let buf = fs::read(path)?;
    let (image, _) = FitsImage::parse(&buf, 0).ok_or("primary image void")?;
    if image.dims[0] != width || image.dims[1] != height {
        return Err(format!("{} is {}x{}", path, image.dims[0], image.dims[1]).into());
    }
    let blank = image.blank();
    let mut out = Vec::with_capacity(width * height);
    let mut missing = 0usize;
    for y in 0..height {
        for x in 0..width {
            let v = image.value_f64(&buf, [x, y, 0]).ok_or("pixel void")?;
            if blank.is_some_and(|b| v == b) {
                out.push(f64::NAN);
                missing += 1;
            } else {
                out.push(v);
            }
        }
    }
    Ok((out, missing))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).ok_or("fits directory absent")?;
    let out = args.get(2).ok_or("zarr root absent")?;
    let width: usize = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(512);
    let height: usize = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(512);
    let chunk_y: u64 = args.get(5).and_then(|v| v.parse().ok()).unwrap_or(height as u64);
    let chunk_x: u64 = args.get(6).and_then(|v| v.parse().ok()).unwrap_or(width as u64);

    let mut names: Vec<String> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".fits"))
        .collect();
    names.sort();
    if names.is_empty() {
        return Err(format!("{dir} holds no fits").into());
    }

    let mut frames = Vec::with_capacity(names.len());
    for name in &names {
        frames.push(read_frame(&Path::new(dir).join(name))?);
    }
    let n_t = frames.len();
    println!("{n_t} frames {width}x{height} from {dir}, chunk {chunk_y}x{chunk_x}");

    let store = Arc::new(FilesystemStore::new(out)?);
    let mut root_attrs = serde_json::Map::new();
    root_attrs.insert("title".into(), json!("Mount Wilson 5250 magnetograms, 1969"));
    root_attrs.insert("observedProperty".into(), json!("iaga:blos"));
    root_attrs.insert("unit".into(), json!("G"));
    root_attrs.insert("procedure".into(), json!("mwo_150ft_spectromagnetograph"));
    let mut objects = frames.iter().filter_map(|f| f.object.clone()).collect::<std::collections::BTreeSet<_>>();
    if objects.len() == 1 {
        if let Some(object) = objects.pop_first() {
            root_attrs.insert("featureOfInterest".into(), json!(object));
        }
    }
    root_attrs.insert(
        "origin".into(),
        json!("https://dataverse.harvard.edu/api/access/datafile/7273037"),
    );
    root_attrs.insert("publisher".into(), json!("Mount Wilson Observatory"));
    root_attrs.insert("license".into(), json!("CC0-1.0"));
    root_attrs.insert("time_scale".into(), json!("utc"));
    root_attrs.insert("time_axis".into(), json!("/time_mjd_utc"));
    GroupBuilder::new()
        .attributes(root_attrs)
        .build(store.clone(), "/")?
        .store_metadata()?;

    let mut blos_attrs = serde_json::Map::new();
    blos_attrs.insert("unit".into(), json!("G"));
    blos_attrs.insert("observedProperty".into(), json!("iaga:blos"));
    blos_attrs.insert(
        "scale".into(),
        json!("fits data times BSCALE 0.1; BLANK -32768 is the fill value"),
    );
    let blos = zarrs::array::ArrayBuilder::new(
        vec![n_t as u64, 1, height as u64, width as u64],
        vec![1, 1, chunk_y, chunk_x],
        data_type::float64(),
        ZARR_NAN_F64,
    )
    .dimension_names(["time", "channel", "y", "x"].into())
    .bytes_to_bytes_codecs(vec![Arc::new(GzipCodec::new(6)?)])
    .attributes(blos_attrs)
    .build(store.clone(), "/blos")?;
    blos.store_metadata()?;
    blos.store_metadata()?;

    let chunk_y = chunk_y as usize;
    let chunk_x = chunk_x as usize;
    if !height.is_multiple_of(chunk_y) || !width.is_multiple_of(chunk_x) {
        return Err(format!("{width}x{height} does not tile at {chunk_x}x{chunk_y}").into());
    }
    let mut missing_first = 0usize;
    let mut tile = vec![0.0f64; chunk_y * chunk_x];
    for (index, frame) in frames.iter().enumerate() {
        let (values, missing) = plane(&frame.path, width, height)?;
        if index == 0 {
            missing_first = missing;
        }
        for ty in 0..height / chunk_y {
            for tx in 0..width / chunk_x {
                let mut n = 0usize;
                for row in 0..chunk_y {
                    let base = (ty * chunk_y + row) * width + tx * chunk_x;
                    tile[n..n + chunk_x].copy_from_slice(&values[base..base + chunk_x]);
                    n += chunk_x;
                }
                blos.store_chunk(
                    &[
                        index as u64,
                        0,
                        ty as u64,
                        tx as u64,
                    ],
                    tile.as_slice(),
                )?;
            }
        }
    }
    println!(
        "frame 0: {missing_first} of {} pixels blank (BLANK -32768), stored as the fill value",
        width * height
    );

    let mut time_attrs = serde_json::Map::new();
    time_attrs.insert("unit".into(), json!("d"));
    time_attrs.insert("scale".into(), json!("utc"));
    time_attrs.insert("description".into(), json!("MJD of DATE-OBS"));
    let time = zarrs::array::ArrayBuilder::new(
        vec![n_t as u64],
        vec![n_t as u64],
        data_type::float64(),
        ZARR_NAN_F64,
    )
    .dimension_names(["time"].into())
    .bytes_to_bytes_codecs(vec![Arc::new(GzipCodec::new(6)?)])
    .attributes(time_attrs)
    .build(store.clone(), "/time_mjd_utc")?;
    time.store_metadata()?;

    let mjds: Vec<f64> = frames.iter().map(|f| f.mjd_utc).collect();
    time.store_chunk(&[0], mjds.as_slice())?;

    let mut worst = 0.0f64;
    let mut worst_at = 0usize;
    for index in [0, n_t / 2, n_t - 1] {
        let back = blos.retrieve_array_subset::<Vec<f64>>(&ArraySubset::new_with_ranges(&[
            index as u64..index as u64 + 1,
            0..1,
            0..height as u64,
            0..width as u64,
        ]))?;
        let (direct, _) = plane(&frames[index].path, width, height)?;
        for (a, b) in back.iter().zip(direct.iter()) {
            let d = match (a.is_nan(), b.is_nan()) {
                (true, true) => 0.0,
                (true, false) | (false, true) => f64::INFINITY,
                (false, false) => (a - b).abs(),
            };
            if d > worst {
                worst = d;
                worst_at = index;
            }
        }
    }
    let read_times = time.retrieve_array_subset::<Vec<f64>>(&ArraySubset::new_with_ranges(&[
        0..n_t as u64,
    ]))?;
    println!(
        "time first {:.6} last {:.6} d",
        read_times[0],
        read_times[n_t - 1]
    );
    println!("roundtrip: three frames read back, max |zarr - fits| = {worst:e} at frame {worst_at}");
    println!("{out}: blos [{n_t},1,{height},{width}] float64");
    Ok(())
}
