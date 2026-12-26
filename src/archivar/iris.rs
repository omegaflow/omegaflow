use super::FieldConfig;
use crate::archivar::fits::{FitsHeader, FitsImage, FitsTable};
use crate::lsk::days_from_civil;

pub const UNIT: &str = "count";

pub fn component_name(comp: u32) -> String {
    format!("iris_{comp:04}")
}

pub fn declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    names
        .iter()
        .enumerate()
        .map(|(comp, _)| {
            let name = component_name(comp as u32);
            FieldConfig {
                key: name.clone(),
                name,
                band_id: None,
                tau,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: UNIT.to_string(),
                freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
                bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
                fold: None,
                aperture: crate::archivar::Aperture::None,
            }
        })
        .collect()
}

fn iso_unix(s: &str) -> Option<f64> {
    let t = s.trim();
    let (date, time) = t.split_once('T')?;
    let mut dparts = date.split('-');
    let year: i64 = dparts.next()?.parse().ok()?;
    let month: i64 = dparts.next()?.parse().ok()?;
    let day: i64 = dparts.next()?.parse().ok()?;
    let time = match time.strip_suffix('Z') {
        Some(t) => t,
        None => time,
    };
    let mut tparts = time.split(':');
    let hour: f64 = tparts.next()?.parse().ok()?;
    let minute: f64 = tparts.next()?.parse().ok()?;
    let sec: f64 = tparts.next()?.parse().ok()?;
    let days = days_from_civil(year, month, day)?;
    Some(days as f64 * 86400.0 + hour * 3600.0 + minute * 60.0 + sec)
}

fn header_time(hdr: &FitsHeader) -> Option<f64> {
    for key in ["T_OBS", "DATE_OBS", "DATE-OBS"] {
        if let Some(s) = hdr.str_unescaped(key)
            && let Some(unix) = iso_unix(&s)
        {
            return Some(unix);
        }
    }
    None
}

fn find_image(bytes: &[u8]) -> Option<(FitsImage, FitsHeader)> {
    let mut off = 0usize;
    while off + 80 <= bytes.len() {
        let (hdr, _) = FitsHeader::parse(bytes, off)?;
        if hdr.value("XTENSION") == Some("'BINTABLE'") {
            let (_, next) = FitsTable::parse(bytes, off)?;
            off = next;
            continue;
        }
        let (img, next) = FitsImage::parse(bytes, off)?;
        if img.dims[0] > 0 && img.dims[1] > 0 {
            return Some((img, hdr));
        }
        off = next;
    }
    None
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let (img, img_hdr) = find_image(bytes)?;
    let primary = FitsHeader::parse(bytes, 0).map(|(h, _)| h);
    let unix = primary
        .as_ref()
        .and_then(header_time)
        .or_else(|| header_time(&img_hdr))?;
    let lsk = crate::archivar::embedded_lsk()?;
    let t = lsk.unix_to_tdb(unix)?;
    let mut out = Vec::new();
    for z in 0..img.dims[2] {
        for y in 0..img.dims[1] {
            for x in 0..img.dims[0] {
                if let Some(v) = img.value_f64(bytes, [x, y, z])
                    && v.is_finite()
                {
                    out.push((t, v, z as u32));
                }
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_bytes_are_void() {
        assert!(parse_series(b"").is_none());
        assert!(parse_series(b"XXXX").is_none());
    }
}
