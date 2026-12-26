use crate::archivar::FieldConfig;
use crate::archivar::fits::{FitsHeader, FitsImage};
use crate::archivar::{LeapSeconds, embedded_lsk};

pub const COMP_FLUX: u32 = 0;
pub const TTL_S: f64 = 604800.0;
pub const TAU_S: f64 = 86400.0;
pub const FORCE_EM: f64 = 0.0;
pub const KERNEL_INVERSE_SQUARE: f64 = 0.0;

const MJD_UNIX_EPOCH: f64 = 40587.0;
const SECS_PER_DAY: f64 = 86400.0;

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_FLUX => Some("fink_cutout_flux_njy"),
        _ => None,
    }
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    vec![FieldConfig {
        key: "fink_cutout_flux_njy".to_string(),
        name: "fink_cutout_flux_njy".to_string(),
        band_id: None,
        tau,
        tau_src: crate::archivar::types::TauSource::Measured,
        unit: "nJy".to_string(),
        freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
        bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
        fold: None,
        aperture: crate::archivar::Aperture::None,
    }]
}

fn mjd_tai_to_tdb(lsk: &LeapSeconds, mjd_tai: f64) -> Option<f64> {
    let unix_tai = (mjd_tai - MJD_UNIX_EPOCH) * SECS_PER_DAY;
    let leap = lsk.leap_at(unix_tai)?;
    lsk.unix_to_tdb(unix_tai - leap)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let (header, _) = FitsHeader::parse(bytes, 0)?;
    let (image, _) = FitsImage::parse(bytes, 0)?;
    let dims = image.dims;
    if dims[0] == 0 || dims[1] == 0 {
        return None;
    }
    let mjd = match header.f64("MJD-OBS") {
        Some(v) if v.is_finite() => v,
        _ => return None,
    };
    let lsk = embedded_lsk()?;
    let epoch = mjd_tai_to_tdb(&lsk, mjd)?;
    let mut out = Vec::new();
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                if let Some(v) = image.value_f64(bytes, [x, y, z])
                    && v.is_finite()
                {
                    out.push((epoch, v, COMP_FLUX));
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
        assert!(parse_series(b"XXXX").is_none());
        assert!(parse_series(b"FKCT\x01\x00\x00\x00").is_none());
    }

    #[test]
    fn declared_field_carries_the_read_site_name_and_unit() {
        let fields = declared_fields(604800.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "fink_cutout_flux_njy");
        assert_eq!(fields[0].unit, "nJy");
        assert_eq!(component_name(COMP_FLUX), Some("fink_cutout_flux_njy"));
        assert_eq!(component_name(99), None);
    }
}
