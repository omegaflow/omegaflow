use std::fs;
use std::sync::Arc;
use std::time::Instant;

use zarrs::array::{Array, ArraySubset};
use zarrs::filesystem::FilesystemStore;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let root = args.get(1).ok_or("zarr root absent")?;
    let store = Arc::new(FilesystemStore::new(root)?);
    let blos = Array::open(store.clone(), "/blos")?;
    let time = Array::open(store, "/time_mjd_utc")?;

    let shape = blos.shape();
    println!("blos shape {shape:?} chunks {:?}", blos.chunk_grid_shape());
    let n_t = shape[0];
    let height = shape[2];
    let width = shape[3];

    let started = Instant::now();
    let frame = blos.retrieve_array_subset::<Vec<f64>>(&ArraySubset::new_with_ranges(&[
        0..1,
        0..1,
        0..height,
        0..width,
    ]))?;
    let frame_ms = started.elapsed().as_secs_f64() * 1e3;
    let sum: f64 = frame.iter().sum();
    let low = frame.iter().cloned().fold(f64::INFINITY, f64::min);
    let high = frame.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    println!(
        "frame 0: {} values, {:.2} MiB chunk, sum {:.6} G, range [{low:.3}, {high:.3}] G in {:.1} ms",
        frame.len(),
        frame.len() as f64 * 8.0 / 1_048_576.0,
        sum,
        frame_ms
    );

    let x = width / 2;
    let y = height / 2;
    let started = Instant::now();
    let series = blos.retrieve_array_subset::<Vec<f64>>(&ArraySubset::new_with_ranges(&[
        0..n_t,
        0..1,
        y..y + 1,
        x..x + 1,
    ]))?;
    let series_ms = started.elapsed().as_secs_f64() * 1e3;
    let times = time.retrieve_array_subset::<Vec<f64>>(&ArraySubset::new_with_ranges(&[
        0..n_t,
    ]))?;
    let low = series.iter().cloned().fold(f64::INFINITY, f64::min);
    let high = series.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    println!(
        "pixel ({x},{y}) over {n_t} frames: {series_ms:.1} ms, {:.0} chunk(s), range [{low:.3}, {high:.3}] G",
        n_t as f64
    );
    println!(
        "series first {:.3} at MJD {:.3}, last {:.3} at MJD {:.3}",
        series[0],
        times[0],
        series[n_t as usize - 1],
        times[n_t as usize - 1]
    );

    let fits_path = args.get(2);
    if let Some(path) = fits_path {
        let buf = fs::read(path)?;
        let (image, _) = omegaflow::archivar::fits::FitsImage::parse(&buf, 0)
            .ok_or("primary image void")?;
        let blank = image.blank();
        let mut worst = 0.0f64;
        let mut unlike = 0usize;
        let mut missing = 0usize;
        for row in 0..height as usize {
            for col in 0..width as usize {
                let direct = image.value_f64(&buf, [col, row, 0]).ok_or("pixel void")?;
                let stored = frame[row * width as usize + col];
                if blank.is_some_and(|b| direct == b) {
                    missing += 1;
                    if !stored.is_nan() {
                        unlike += 1;
                    }
                    continue;
                }
                if stored.is_nan() {
                    unlike += 1;
                } else {
                    worst = worst.max((direct - stored).abs());
                }
            }
        }
        println!(
            "frame 0 against {path}: max |zarr - fits| = {worst:e}, {missing} blank pixels, {unlike} unlike"
        );
    }
    Ok(())
}
