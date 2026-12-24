use crate::archivar::FieldConfig;

pub const MAGIC: [u8; 4] = *b"AICU";
pub const REC_BYTES: usize = 6 * 8;

pub const SLOT_X: usize = 0;
pub const SLOT_Y: usize = 1;
pub const SLOT_VAL: usize = 2;
pub const SLOT_EPOCH: usize = 3;
pub const SLOT_BAND: usize = 4;
pub const SLOT_PRESENCE: usize = 5;

pub const BANDS: [(u32, &str); 7] = [
    (0, "94"),
    (1, "131"),
    (2, "171"),
    (3, "193"),
    (4, "211"),
    (5, "304"),
    (6, "335"),
];

pub fn band_component(wavelength: u32) -> Option<u32> {
    BANDS
        .iter()
        .find(|(_, name)| *name == wavelength.to_string())
        .map(|(comp, _)| *comp)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        0 => Some("aia_cutout_94_dn"),
        1 => Some("aia_cutout_131_dn"),
        2 => Some("aia_cutout_171_dn"),
        3 => Some("aia_cutout_193_dn"),
        4 => Some("aia_cutout_211_dn"),
        5 => Some("aia_cutout_304_dn"),
        6 => Some("aia_cutout_335_dn"),
        _ => None,
    }
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    BANDS
        .iter()
        .filter_map(|(comp, _)| {
            let name = component_name(*comp)?.to_string();
            Some(FieldConfig {
                key: name.clone(),
                name,
                band_id: None,
                tau,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: "{count}".to_string(),
                freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
                bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
                fold: None,
                aperture: crate::archivar::Aperture::None,
            })
        })
        .collect()
}

pub fn write_bin(records: &[[f64; 6]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + records.len() * REC_BYTES);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for r in records {
        for v in r {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

pub fn parse_bin(bytes: &[u8]) -> Option<Vec<[f64; 6]>> {
    if bytes.len() < 8 || bytes[0..4] != MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != 8 + n * REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let base = 8 + i * REC_BYTES;
        let mut r = [0.0f64; 6];
        for (k, slot) in r.iter_mut().enumerate() {
            let o = base + k * 8;
            *slot = f64::from_le_bytes(bytes[o..o + 8].try_into().ok()?);
        }
        if !r[SLOT_X].is_finite() || !r[SLOT_Y].is_finite() || !r[SLOT_EPOCH].is_finite() {
            return None;
        }
        let band = r[SLOT_BAND];
        if band < 0.0 || band.fract() != 0.0 {
            return None;
        }
        component_name(band as u32)?;
        if r[SLOT_PRESENCE] != 0.0 && r[SLOT_PRESENCE] != 1.0 {
            return None;
        }
        out.push(r);
    }
    Some(out)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_bin(bytes)?;
    Some(
        records
            .iter()
            .filter(|r| r[SLOT_PRESENCE] == 1.0)
            .map(|r| (r[SLOT_EPOCH], r[SLOT_VAL], r[SLOT_BAND] as u32))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(x: f64, y: f64, val: Option<f64>, epoch: f64, band: f64) -> [f64; 6] {
        let mut r = [0.0f64; 6];
        r[SLOT_X] = x;
        r[SLOT_Y] = y;
        r[SLOT_EPOCH] = epoch;
        r[SLOT_BAND] = band;
        match val {
            Some(v) => {
                r[SLOT_VAL] = v;
                r[SLOT_PRESENCE] = 1.0;
            }
            None => r[SLOT_PRESENCE] = 0.0,
        }
        r
    }

    #[test]
    fn bin_roundtrip_keeps_every_slot() {
        let records = vec![
            record(-10.5, 20.25, Some(7.0), 1400.0, 2.0),
            record(1.0, 2.0, None, 1400.0, 2.0),
        ];
        let bytes = write_bin(&records);
        assert_eq!(bytes.len(), 8 + 2 * REC_BYTES);
        assert_eq!(parse_bin(&bytes).unwrap(), records);
    }

    #[test]
    fn an_absent_pixel_keeps_no_series_row() {
        let bytes = write_bin(&[
            record(0.0, 0.0, Some(12.5), 1400.0, 6.0),
            record(0.0, 0.0, None, 1400.0, 6.0),
        ]);
        assert_eq!(parse_series(&bytes).unwrap(), vec![(1400.0, 12.5, 6)]);
    }

    #[test]
    fn a_foreign_or_truncated_bin_is_void() {
        assert!(parse_bin(b"XXXX").is_none());
        let bytes = write_bin(&[record(0.0, 0.0, Some(1.0), 2.0, 0.0)]);
        assert!(parse_bin(&bytes[..bytes.len() - 1]).is_none());
        assert!(parse_series(b"AICU\x01\x00\x00\x00").is_none());
    }

    #[test]
    fn declared_fields_carry_the_cutout_names_and_dn_unit() {
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 7);
        assert_eq!(fields[0].name, "aia_cutout_94_dn");
        assert_eq!(fields[6].name, "aia_cutout_335_dn");
        assert_eq!(fields[0].unit, "{count}");
        assert_eq!(component_name(6), Some("aia_cutout_335_dn"));
        assert_eq!(component_name(7), None);
    }

    #[test]
    fn band_components_map_the_seven_aia_channels() {
        assert_eq!(band_component(94), Some(0));
        assert_eq!(band_component(335), Some(6));
        assert_eq!(band_component(170), None);
    }
}
