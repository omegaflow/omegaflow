use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::geo::{GbcoRec, parse_geotiff_elevation};
use omegaflow::archivar::tiff::parse_tiff;

const NETLOC: &str = "gmrt.org";
const GRIDSERVER: &str = "https://www.gmrt.org/services/GridServer";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn grid_url(minlon: f64, maxlon: f64, minlat: f64, maxlat: f64) -> String {
    format!(
        "{GRIDSERVER}?minlongitude={minlon}&maxlongitude={maxlon}&minlatitude={minlat}&maxlatitude={maxlat}&format=geotiff"
    )
}

fn report_value_ranges(recs: &[GbcoRec]) {
    let min = recs.iter().map(|r| r.elev).fold(f64::INFINITY, f64::min);
    let max = recs
        .iter()
        .map(|r| r.elev)
        .fold(f64::NEG_INFINITY, f64::max);
    let mean = recs.iter().map(|r| r.elev).sum::<f64>() / recs.len() as f64;
    eprintln!("elevation: min {min:.3} max {max:.3} mean {mean:.3} m");
}

fn run(args: &[String]) -> Result<(), String> {
    if arg_value(args, "--out").is_some() || arg_value(args, "--out-bin").is_some() {
        return Err(
            "--out refused: the raw GMRT GeoTIFF is the asset; no compiled derivative is written"
                .to_string(),
        );
    }
    let parse_deg = |name: &str| -> Result<f64, String> {
        let Some(v) = arg_value(args, name) else {
            return Err(format!(
                "{name} <deg>: the bbox corner is never silent — refused"
            ));
        };
        v.parse::<f64>()
            .map_err(|_| format!("{name} {v} does not parse as degrees"))
    };
    let minlon = parse_deg("--minlongitude")?;
    let maxlon = parse_deg("--maxlongitude")?;
    let minlat = parse_deg("--minlatitude")?;
    let maxlat = parse_deg("--maxlatitude")?;
    if !minlon.is_finite() || !maxlon.is_finite() || !minlat.is_finite() || !maxlat.is_finite() {
        return Err("a bbox corner is not finite — refused".to_string());
    }
    if minlon >= maxlon || minlat >= maxlat {
        return Err(format!(
            "bbox {minlon},{maxlon} × {minlat},{maxlat} carries no positive extent — refused"
        ));
    }
    if minlon < -180.0 || maxlon > 180.0 || minlat < -90.0 || maxlat > 90.0 {
        return Err(format!(
            "bbox {minlon},{maxlon} × {minlat},{maxlat} lies outside the geographic grid — refused"
        ));
    }
    let url = grid_url(minlon, maxlon, minlat, maxlat);
    eprintln!("gmrt: {url}");
    let bytes = fetch_raw_bytes(&url).ok_or_else(|| format!("{url}: fetch returned void"))?;
    let Some(img) = parse_tiff(&bytes) else {
        return Err(
            "the GridServer body does not read as a GeoTIFF the reader parses — nothing written"
                .to_string(),
        );
    };
    eprintln!(
        "image {}×{}, samples/pixel {}, bits {:?}, compression {}, photometric {:?}",
        img.width,
        img.height,
        img.samples_per_pixel,
        img.bits_per_sample,
        img.compression,
        img.photometric
    );
    let recs = parse_geotiff_elevation(&bytes)
        .ok_or_else(|| "the GeoTIFF carries no finite float32 elevation cell".to_string())?;
    report_value_ranges(&recs);
    eprintln!(
        "{}: {} elevation records from the raw GeoTIFF (raw bytes stay the asset)",
        url,
        recs.len()
    );
    let _ = NETLOC;
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("gmrt_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omegaflow::archivar::geo::parse_geotiff_elevation;

    #[test]
    fn grid_url_carries_the_bbox() {
        assert_eq!(
            grid_url(-10.0, -9.0, 40.0, 41.0),
            "https://www.gmrt.org/services/GridServer?minlongitude=-10&maxlongitude=-9&minlatitude=40&maxlatitude=41&format=geotiff"
        );
        assert_eq!(
            grid_url(-9.5, -9.0, 40.25, 40.75),
            "https://www.gmrt.org/services/GridServer?minlongitude=-9.5&maxlongitude=-9&minlatitude=40.25&maxlatitude=40.75&format=geotiff"
        );
    }

    fn synth_tif(width: u16, height: u16, samples: &[f32]) -> Vec<u8> {
        let ifd_count = 11u16;
        let ifd_off = 8usize;
        let ifd_len = 2 + ifd_count as usize * 12 + 4;
        let scale_off = ifd_off + ifd_len;
        let tie_off = scale_off + 24;
        let pix_off = tie_off + 48;
        let row_bytes = width as u32 * 4;
        let strip_bytes = row_bytes * height as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"II");
        out.extend_from_slice(&42u16.to_le_bytes());
        out.extend_from_slice(&(ifd_off as u32).to_le_bytes());
        out.extend_from_slice(&ifd_count.to_le_bytes());
        let mut entry = |tag: u16, ftype: u16, count: u32, value: u32| {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&ftype.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&value.to_le_bytes());
        };
        entry(256, 3, 1, width as u32);
        entry(257, 3, 1, height as u32);
        entry(258, 3, 1, 32);
        entry(259, 3, 1, 1);
        entry(262, 3, 1, 1);
        entry(273, 4, 1, pix_off as u32);
        entry(277, 3, 1, 1);
        entry(278, 4, 1, height as u32);
        entry(279, 4, 1, strip_bytes);
        entry(33550, 12, 3, scale_off as u32);
        entry(33922, 12, 6, tie_off as u32);
        out.extend_from_slice(&0u32.to_le_bytes());
        for v in [0.5f64, 0.5, 0.0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0f64, 0.0, 0.0, 40.0, -10.0, 0.0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        assert_eq!(out.len(), pix_off + samples.len() * 4);
        out
    }

    #[test]
    fn raw_geotiff_yields_cell_centres_and_elevation() {
        let tif = synth_tif(2, 2, &[-294.0, f32::NAN, 120.5, -10.0]);
        let recs = parse_geotiff_elevation(&tif).expect("the GeoTIFF parses");
        assert_eq!(recs.len(), 3);
        assert!((recs[0].lat - 40.25).abs() < 1e-9);
        assert!((recs[0].lon + 9.75).abs() < 1e-9);
        assert!((recs[0].elev + 294.0).abs() < 1e-6);
        assert!((recs[2].elev + 10.0).abs() < 1e-6);
        assert!(parse_geotiff_elevation(b"not a tiff").is_none());
    }
}
