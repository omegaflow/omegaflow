use crate::archivar::geo::{COMP_KPVT_MAP_VALUE, GeoRec};
use crate::fits::{FitsHeader, FitsImage};
use crate::lsk::{LeapSeconds, days_from_civil};

const SECONDS_PER_DAY: f64 = 86400.0;

pub struct KpvtScan {
    pub records: Vec<GeoRec>,
    pub cols: usize,
    pub rows: usize,
    pub blanked: usize,
    pub non_finite: usize,
}

pub fn parse_epoch(text: &str) -> Option<(i64, f64)> {
    let text = text.trim().trim_matches('\'').trim();
    let text = text.split(',').next()?.trim();
    let (date, clock) = match text.split_once(['T', ' ', '_']) {
        Some((d, t)) => (d, Some(t.trim())),
        None => (text, None),
    };
    let sep = if date.contains('-') {
        '-'
    } else if date.contains('.') {
        '.'
    } else if date.contains('/') {
        '/'
    } else {
        return None;
    };
    let parts: Vec<&str> = date.split(sep).collect();
    if parts.len() != 3 {
        return None;
    }
    let (year, month, day) = if parts[0].len() == 4 {
        (
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
            parts[2].parse::<i64>().ok()?,
        )
    } else if parts[2].len() == 4 {
        (
            parts[2].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
            parts[0].parse::<i64>().ok()?,
        )
    } else {
        let y2 = parts[2].parse::<i64>().ok()?;
        let year = if y2 >= 50 { 1900 + y2 } else { 2000 + y2 };
        (
            year,
            parts[1].parse::<i64>().ok()?,
            parts[0].parse::<i64>().ok()?,
        )
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    let seconds = match clock {
        Some(t) => {
            let mut it = t.split(':');
            let hh: f64 = it.next()?.parse().ok()?;
            let mm: f64 = it.next()?.parse().ok()?;
            let ss: f64 = it.next()?.parse().ok()?;
            if !(0.0..24.0).contains(&hh) || !(0.0..60.0).contains(&mm) {
                return None;
            }
            if !(0.0..=60.0).contains(&ss) {
                return None;
            }
            hh * 3600.0 + mm * 60.0 + ss
        }
        None => return None,
    };
    Some((days, seconds))
}

fn map_day(header: &FitsHeader, epoch: Option<(i64, f64)>) -> Option<(i64, f64)> {
    if epoch.is_some() {
        return epoch;
    }
    for key in ["T_OBS", "DATE-OBS", "DATE"] {
        if let Some(s) = header.str_unescaped(key)
            && let Some(parsed) = parse_epoch(&s)
        {
            return Some(parsed);
        }
    }
    None
}

pub fn pixel_lat_lon(x: usize, y: usize, cols: usize, rows: usize) -> (f64, f64) {
    let sin_lat = -1.0 + 2.0 * (y as f64 + 0.5) / rows as f64;
    let lat = sin_lat.clamp(-1.0, 1.0).asin().to_degrees();
    let lon = (x as f64 + 0.5) * 360.0 / cols as f64;
    (lat, lon)
}

pub fn parse_raw_with(
    bytes: &[u8],
    lsk: &LeapSeconds,
    epoch: Option<(i64, f64)>,
) -> Result<KpvtScan, String> {
    let (header, _) = FitsHeader::parse(bytes, 0).ok_or_else(|| "FITS header parses void".to_string())?;
    let (img, _) = FitsImage::parse(bytes, 0)
        .ok_or_else(|| "FITS image parses void (truncated or unsupported BITPIX)".to_string())?;
    let (cols, rows) = (img.dims[0], img.dims[1]);
    if img.bitpix != 16 {
        return Err(format!("BITPIX {}, expected 16", img.bitpix));
    }
    let bscale = match header.f64("BSCALE") {
        Some(v) => v,
        None => 1.0,
    };
    let bzero = header
        .f64("BZERO")
        .ok_or_else(|| "BZERO absent — the KPVT map carries BSCALE/BZERO".to_string())?;
    let blank = header
        .int("BLANK")
        .map(|b| b as f64 * bscale + bzero)
        .filter(|b| b.is_finite());
    let Some((day, day_seconds)) = map_day(&header, epoch) else {
        return Err(
            "header carries neither DATE nor T_OBS — pass --epoch YYYY-MM-DD".to_string(),
        );
    };
    let unix = day as f64 * SECONDS_PER_DAY + day_seconds;
    let tdb = lsk
        .unix_to_tdb(unix)
        .ok_or_else(|| format!("leap-second kernel has no entry for unix {unix}"))?;
    let mut records = Vec::with_capacity(cols * rows);
    let mut blanked = 0usize;
    let mut non_finite = 0usize;
    for y in 0..rows {
        for x in 0..cols {
            let Some(v) = img.value_f64(bytes, [x, y, 0]) else {
                non_finite += 1;
                continue;
            };
            if !v.is_finite() {
                non_finite += 1;
                continue;
            }
            if let Some(b) = blank
                && v == b
            {
                blanked += 1;
                continue;
            }
            let (lat, lon) = pixel_lat_lon(x, y, cols, rows);
            records.push(GeoRec {
                t: tdb,
                lat,
                lon,
                alt: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                val: v,
                comp: COMP_KPVT_MAP_VALUE,
                station: 0,
            });
        }
    }
    if records.is_empty() {
        return Err("no finite pixel".to_string());
    }
    Ok(KpvtScan {
        records,
        cols,
        rows,
        blanked,
        non_finite,
    })
}

pub fn parse_raw(bytes: &[u8]) -> Option<Vec<GeoRec>> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_raw_with(bytes, &lsk, None)
        .ok()
        .map(|scan| scan.records)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(key: &str, value: &str) -> String {
        let mut s = format!("{key:<8}= {value:>20}");
        while s.len() < 80 {
            s.push(' ');
        }
        s
    }

    fn fits_fixture(values: &[i16], w: usize, h: usize, date: Option<&str>) -> Vec<u8> {
        let mut out = String::new();
        out.push_str(&card("SIMPLE", "T"));
        out.push_str(&card("BITPIX", "16"));
        out.push_str(&card("NAXIS", "2"));
        out.push_str(&card("NAXIS1", &w.to_string()));
        out.push_str(&card("NAXIS2", &h.to_string()));
        out.push_str(&card("BLANK", "-32768"));
        out.push_str(&card("BSCALE", "0.1"));
        out.push_str(&card("BZERO", "0.0"));
        if let Some(d) = date {
            out.push_str(&card("DATE", &format!("'{d}'")));
        }
        out.push_str(&card("END", ""));
        while out.len() % 2880 != 0 {
            out.push(' ');
        }
        let mut bytes = out.into_bytes();
        for v in values {
            bytes.extend_from_slice(&v.to_be_bytes());
        }
        bytes
    }

    #[test]
    fn epoch_reads_the_kpvt_date_card() {
        assert_eq!(
            parse_epoch("22-02-96"),
            Some((days_from_civil(1996, 2, 22).unwrap(), 0.0))
        );
        assert_eq!(
            parse_epoch("1966-05-19T07:49:49"),
            Some((days_from_civil(1966, 5, 19).unwrap(), 7.0 * 3600.0 + 49.0 * 60.0 + 49.0))
        );
        assert_eq!(parse_epoch("nonsense"), None);
    }

    #[test]
    fn the_first_row_is_the_south_pole_and_the_first_column_is_lon_zero() {
        let (lat0, lon0) = pixel_lat_lon(0, 0, 360, 180);
        let (lat1, _) = pixel_lat_lon(0, 179, 360, 180);
        assert!(lat0 < -83.0 && lat0 > -84.0, "lat0 {lat0}");
        assert!(lat1 > 83.0 && lat1 < 84.0, "lat1 {lat1}");
        assert!((lon0 - 0.5).abs() < 1e-12, "lon0 {lon0}");
    }

    #[test]
    fn raw_fits_scales_and_drops_blank_cells() {
        let values = [10i16, 20, -10, -32768];
        let bytes = fits_fixture(&values, 2, 2, Some("22-02-96"));
        let recs = parse_raw(&bytes).expect("raw KPVT FITS parses");
        assert_eq!(recs.len(), 3);
        assert!((recs[0].val - 1.0).abs() < 1e-9);
        assert!((recs[1].val - 2.0).abs() < 1e-9);
        assert!((recs[2].val - (-1.0)).abs() < 1e-9);
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let expect = lsk
            .unix_to_tdb(days_from_civil(1996, 2, 22).unwrap() as f64 * 86400.0)
            .unwrap();
        assert!((recs[0].t - expect).abs() < 1e-6);
        let undated = fits_fixture(&values, 2, 2, None);
        assert!(parse_raw(&undated).is_none());
    }
}
