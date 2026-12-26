use crate::archivar::geo::{
    COMP_MWO_DP_VLOS, COMP_MWO_MP_BLOS, GeoRec,
};
use crate::fits::{FitsHeader, FitsImage};
use crate::lsk::{LeapSeconds, days_from_civil};

const SECONDS_PER_DAY: f64 = 86400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mp,
    Dp,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mp" => Some(Kind::Mp),
            "dp" => Some(Kind::Dp),
            _ => None,
        }
    }

    fn default_bunit(self) -> &'static str {
        match self {
            Kind::Mp => "GAUSS",
            Kind::Dp => "KM/SEC",
        }
    }

    fn value_scale(self) -> f64 {
        match self {
            Kind::Mp => 1e-4,
            Kind::Dp => 1e3,
        }
    }

    fn comp(self) -> u32 {
        match self {
            Kind::Mp => COMP_MWO_MP_BLOS,
            Kind::Dp => COMP_MWO_DP_VLOS,
        }
    }
}

pub struct MwoScan {
    pub records: Vec<GeoRec>,
    pub cols: usize,
    pub rows: usize,
    pub blanked: usize,
    pub outside: usize,
    pub unreadable: usize,
    pub bunit_absent: bool,
}

fn bunit_scale(kind: Kind, header: &FitsHeader) -> Option<(f64, bool)> {
    let Some(raw) = header.str_unescaped("BUNIT") else {
        eprintln!(
            "BUNIT absent in header — using the {kind:?} canonical {:?} (measured gap)",
            kind.default_bunit()
        );
        return Some((kind.value_scale(), true));
    };
    let unit: String = raw
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    let matches = match kind {
        Kind::Mp => unit == "GAUSS" || unit == "G",
        Kind::Dp => unit == "KM/SEC" || unit == "KM/S" || unit == "KM.S-1",
    };
    if !matches {
        return None;
    }
    Some((kind.value_scale(), false))
}

fn parse_date_obs(text: &str) -> Option<(i64, i64, i64)> {
    let date = text.split(',').next()?.trim().trim_matches('\'');
    let parts: Vec<&str> = date.split('-').collect();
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
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
        )
    } else {
        let y2 = parts[2].parse::<i64>().ok()?;
        let year = if y2 >= 50 { 1900 + y2 } else { 2000 + y2 };
        (
            year,
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
        )
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some((year, month, day))
}

pub fn parse_epoch(text: &str) -> Option<(i64, f64)> {
    let text = text.trim();
    let (date, clock) = match text.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t.trim())),
        None => (text, None),
    };
    let (year, month, day) = if date.contains('-') {
        let parts: Vec<&str> = date.split('-').collect();
        if parts.len() != 3 {
            return None;
        }
        if parts[0].len() == 4 {
            (
                parts[0].parse().ok()?,
                parts[1].parse().ok()?,
                parts[2].parse().ok()?,
            )
        } else {
            parse_date_obs(date)?
        }
    } else if date.contains('.') {
        let parts: Vec<&str> = date.split('.').collect();
        if parts.len() != 3 {
            return None;
        }
        if parts[0].len() == 4 {
            (
                parts[0].parse().ok()?,
                parts[1].parse().ok()?,
                parts[2].parse().ok()?,
            )
        } else {
            (
                parts[2].parse().ok()?,
                parts[0].parse().ok()?,
                parts[1].parse().ok()?,
            )
        }
    } else {
        return None;
    };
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

fn map_time(header: &FitsHeader, epoch: Option<(i64, f64)>) -> Option<(i64, f64)> {
    if epoch.is_some() {
        return epoch;
    }
    let text = header.str_unescaped("DATE-OBS")?;
    let (year, month, day) = parse_date_obs(&text)?;
    let days = days_from_civil(year, month, day)?;
    let hours = header.f64("TAVG-UT")?;
    if !(0.0..24.0).contains(&hours) {
        return None;
    }
    Some((days, hours * 3600.0))
}

fn pixel_lat_lon(
    col: usize,
    row: usize,
    x0: f64,
    y0: f64,
    r0: f64,
    b0: f64,
    cenlon: f64,
) -> Option<(f64, f64)> {
    let x = (col as f64 + 1.0 - x0) / r0;
    let y = -((row as f64 + 1.0 - y0) / r0);
    let rho2 = x * x + y * y;
    if rho2 > 1.0 {
        return None;
    }
    let z = (1.0 - rho2).sqrt();
    let (sin_b0, cos_b0) = b0.sin_cos();
    let lat = (y * cos_b0 + z * sin_b0)
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    let off = x.atan2(z * cos_b0 - y * sin_b0).to_degrees();
    let lon = (cenlon + off).rem_euclid(360.0);
    Some((lat, lon))
}

pub fn parse_raw_with(
    bytes: &[u8],
    kind: Kind,
    lsk: &LeapSeconds,
    epoch: Option<(i64, f64)>,
    cenlon_override: Option<f64>,
) -> Result<MwoScan, String> {
    let (header, _) =
        FitsHeader::parse(bytes, 0).ok_or_else(|| "FITS header parses void".to_string())?;
    let (img, _) = FitsImage::parse(bytes, 0)
        .ok_or_else(|| "FITS image parses void (truncated or unsupported BITPIX)".to_string())?;
    let (cols, rows) = (img.dims[0], img.dims[1]);
    if cols != rows {
        return Err(format!("{cols}x{rows} is not a square solar disk"));
    }
    if img.bitpix != 16 {
        return Err(format!("BITPIX {}, expected 16", img.bitpix));
    }
    let Some((scale, bunit_absent)) = bunit_scale(kind, &header) else {
        return Err(format!(
            "BUNIT does not match --kind {:?} (expected {:?})",
            kind,
            kind.default_bunit()
        ));
    };
    let bscale = match header.f64("BSCALE") {
        Some(v) => v,
        None => 1.0,
    };
    let bzero = header
        .f64("BZERO")
        .ok_or_else(|| "BZERO absent — the MWO magnetogram carries BSCALE/BZERO".to_string())?;
    let blank = header
        .int("BLANK")
        .map(|b| b as f64 * bscale + bzero)
        .filter(|b| b.is_finite());
    let x0 = match header.f64("X0") {
        Some(v) => v,
        None => (cols as f64 + 1.0) / 2.0,
    };
    let y0 = match header.f64("Y0") {
        Some(v) => v,
        None => (rows as f64 + 1.0) / 2.0,
    };
    let r0 = match header.f64("R0") {
        Some(v) => v,
        None => cols.min(rows) as f64 / 2.0,
    }
    .max(1.0);
    let b0 = header
        .f64("B0")
        .ok_or_else(|| "B0 absent — the magnetogram needs the solar B angle".to_string())?;
    let cenlon = match header.f64("CENLON") {
        Some(v) => v,
        None => match cenlon_override {
            Some(v) => v,
            None => {
                return Err("CENLON absent — pass --cenlon <degrees>; the longitude frame stays undefined".to_string());
            }
        },
    };
    let Some((day, day_seconds)) = map_time(&header, epoch) else {
        return Err(
            "DATE-OBS/TAVG-UT absent or unreadable — pass --epoch YYYY-MM-DD[THH:MM:SS]".to_string(),
        );
    };
    let unix = day as f64 * SECONDS_PER_DAY + day_seconds;
    let tdb = lsk
        .unix_to_tdb(unix)
        .ok_or_else(|| format!("leap-second kernel has no entry for unix {unix}"))?;
    let mut records: Vec<GeoRec> = Vec::with_capacity(cols * rows);
    let mut blanked = 0usize;
    let mut outside = 0usize;
    let mut unreadable = 0usize;
    for row in 0..rows {
        for col in 0..cols {
            let Some((lat, lon)) = pixel_lat_lon(col, row, x0, y0, r0, b0, cenlon) else {
                outside += 1;
                continue;
            };
            let Some(v) = img.value_f64(bytes, [col, row, 0]) else {
                unreadable += 1;
                continue;
            };
            if !v.is_finite() {
                unreadable += 1;
                continue;
            }
            if let Some(b) = blank
                && v == b
            {
                blanked += 1;
                continue;
            }
            records.push(GeoRec {
                t: tdb,
                lat,
                lon,
                alt: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                val: v * scale,
                comp: kind.comp(),
                station: 0,
            });
        }
    }
    if records.is_empty() {
        return Err("no measured disk pixel".to_string());
    }
    Ok(MwoScan {
        records,
        cols,
        rows,
        blanked,
        outside,
        unreadable,
        bunit_absent,
    })
}

pub fn parse_raw(bytes: &[u8], kind: Kind) -> Option<Vec<GeoRec>> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_raw_with(bytes, kind, &lsk, None, None)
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

    fn fits_fixture(values: &[i16], w: usize, h: usize, bunit: Option<&str>) -> Vec<u8> {
        let mut out = String::new();
        out.push_str(&card("SIMPLE", "T"));
        out.push_str(&card("BITPIX", "16"));
        out.push_str(&card("NAXIS", "2"));
        out.push_str(&card("NAXIS1", &w.to_string()));
        out.push_str(&card("NAXIS2", &h.to_string()));
        out.push_str(&card("BLANK", "-32768"));
        out.push_str(&card("BSCALE", "0.1"));
        out.push_str(&card("BZERO", "0.0"));
        if let Some(u) = bunit {
            out.push_str(&card("BUNIT", &format!("'{u}'")));
        }
        out.push_str(&card("DATE-OBS", "'01-01-13,   2'"));
        out.push_str(&card("TAVG-UT", "22.8830"));
        out.push_str(&card("X0", "2.5"));
        out.push_str(&card("Y0", "2.5"));
        out.push_str(&card("R0", "1.2"));
        out.push_str(&card("B0", "-0.054857"));
        out.push_str(&card("CENLON", "314.4551"));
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
    fn date_obs_and_time_read_the_mwo_cards() {
        assert_eq!(parse_date_obs("01-01-13,   2"), Some((2013, 1, 1)));
        assert_eq!(parse_date_obs("11-14-95"), Some((1995, 11, 14)));
        assert_eq!(parse_date_obs("nonsense"), None);
        assert_eq!(
            parse_epoch("2013-01-01T22:53:00"),
            Some((days_from_civil(2013, 1, 1).unwrap(), 82380.0))
        );
        assert_eq!(
            parse_epoch("01-01-13"),
            Some((days_from_civil(2013, 1, 1).unwrap(), 0.0))
        );
    }

    #[test]
    fn bunit_is_the_header_card() {
        let mp = fits_fixture(&[0i16; 4], 2, 2, Some("GAUSS"));
        let (h, _) = FitsHeader::parse(&mp, 0).unwrap();
        assert_eq!(bunit_scale(Kind::Mp, &h), Some((1e-4, false)));
        let dp = fits_fixture(&[0i16; 4], 2, 2, Some("KM/SEC"));
        let (h, _) = FitsHeader::parse(&dp, 0).unwrap();
        assert_eq!(bunit_scale(Kind::Dp, &h), Some((1e3, false)));
        let absent = fits_fixture(&[0i16; 4], 2, 2, None);
        let (h, _) = FitsHeader::parse(&absent, 0).unwrap();
        assert_eq!(bunit_scale(Kind::Mp, &h), Some((1e-4, true)));
    }

    #[test]
    fn the_disk_centre_sits_at_b0_and_the_central_meridian() {
        let (lat, lon) = pixel_lat_lon(9, 9, 10.0, 10.0, 10.0, 0.1, 314.4551).unwrap();
        assert!((lat - 0.1f64.to_degrees()).abs() < 1e-9, "lat {lat}");
        assert!((lon - 314.4551).abs() < 1e-9, "lon {lon}");
    }

    #[test]
    fn raw_fits_scales_values_and_skips_blank() {
        let mut values = [10i16; 16];
        values[5] = -32768;
        let bytes = fits_fixture(&values, 4, 4, Some("GAUSS"));
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let scan = parse_raw_with(&bytes, Kind::Mp, &lsk, None, None).unwrap();
        assert_eq!(scan.records.len(), 15);
        assert_eq!(scan.blanked, 1);
        assert!((scan.records[0].val - 1e-4).abs() < 1e-12);
        assert_eq!(scan.records[0].comp, COMP_MWO_MP_BLOS);
    }
}
