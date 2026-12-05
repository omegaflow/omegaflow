use crate::archivar::{Aperture, FieldConfig };

pub const MAGIC: [u8; 4] = *b"POES";
pub const HEADER_BYTES: usize = 8;
pub const FIELDS: usize = 3;
pub const RECORD_BYTES: usize = FIELDS * 8;

pub const ORBIT_MAGIC: [u8; 4] = *b"POEO";
pub const ORBIT_RECORD_BYTES: usize = 32;

pub const COMP_ELE_FLUX: u32 = 0;
pub const COMP_PRO_P6_FLUX: u32 = 1;

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_ELE_FLUX, "poes19_meped_ele_flux", "pfu"),
    (COMP_PRO_P6_FLUX, "poes19_meped_pro_p6_flux", "pfu"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Poes19MepedRecord {
    pub t_unix: f64,
    pub ele_flux: f64,
    pub pro_p6_flux: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OrbitSample {
    pub t: f64,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: f64,
}

impl Poes19MepedRecord {
    fn values(&self) -> [(u32, f64); 2] {
        [
            (COMP_ELE_FLUX, self.ele_flux),
            (COMP_PRO_P6_FLUX, self.pro_p6_flux),
        ]
    }
}

pub fn parse_bin(bytes: &[u8]) -> Option<Vec<Poes19MepedRecord>> {
    if bytes.len() < HEADER_BYTES || bytes[0..4] != MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != HEADER_BYTES + n * RECORD_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = HEADER_BYTES;
    for _ in 0..n {
        let t_unix = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let ele_flux = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let pro_p6_flux = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        if !t_unix.is_finite() || !ele_flux.is_finite() || !pro_p6_flux.is_finite() {
            return None;
        }
        out.push(Poes19MepedRecord {
            t_unix,
            ele_flux,
            pro_p6_flux,
        });
    }
    Some(out)
}

pub fn parse_orbit(bytes: &[u8]) -> Option<Vec<OrbitSample>> {
    if bytes.len() < HEADER_BYTES || bytes[0..4] != ORBIT_MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != HEADER_BYTES + n * ORBIT_RECORD_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = HEADER_BYTES;
    for _ in 0..n {
        let t = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let lat_deg = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let lon_deg = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let alt_m = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        if !t.is_finite() || !lat_deg.is_finite() || !lon_deg.is_finite() || !alt_m.is_finite() {
            return None;
        }
        out.push(OrbitSample {
            t,
            lat_deg,
            lon_deg,
            alt_m,
        });
    }
    Some(out)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    COLUMNS
        .iter()
        .map(|(_, name, unit)| FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: (*unit).to_string(),
            freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: Aperture::None,
        })
        .collect()
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_bin(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len() * 2);
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        for (comp, v) in r.values() {
            out.push((t, v, comp));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(records: &[[f64; FIELDS]]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&(records.len() as u32).to_le_bytes());
        for r in records {
            for v in r {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    fn pack_orbit(records: &[[f64; 4]]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&ORBIT_MAGIC);
        out.extend_from_slice(&(records.len() as u32).to_le_bytes());
        for r in records {
            for v in r {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn roundtrip_holds_for_the_compiler_layout() {
        let records = [[1_700_000_000.0, 12.5, 3.25], [1_700_000_002.0, 0.0, 0.0]];
        let parsed = parse_bin(&pack(&records)).expect("bin parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].t_unix, 1_700_000_000.0);
        assert_eq!(parsed[0].ele_flux, 12.5);
        assert_eq!(parsed[0].pro_p6_flux, 3.25);
        assert_eq!(parsed[1].ele_flux, 0.0);
    }

    #[test]
    fn foreign_magic_and_short_body_are_void() {
        assert!(parse_bin(b"XXXX").is_none());
        assert!(parse_bin(b"POES").is_none());
        let good = pack(&[[0.0; FIELDS]]);
        assert!(parse_bin(&good[..good.len() - 1]).is_none());
    }

    #[test]
    fn an_absent_value_is_never_a_fabricated_zero() {
        let mut bytes = pack(&[[100.0, 1.0, 2.0]]);
        let pro = 8 + 16;
        bytes[pro..pro + 8].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(parse_bin(&bytes).is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_ELE_FLUX), Some("poes19_meped_ele_flux"));
        assert_eq!(
            component_name(COMP_PRO_P6_FLUX),
            Some("poes19_meped_pro_p6_flux")
        );
        assert_eq!(component_name(2), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].name, "poes19_meped_ele_flux");
        assert_eq!(fields[1].unit, "pfu");
    }

    #[test]
    fn parse_series_yields_both_channels_per_epoch() {
        let bytes = pack(&[[1_700_000_000.0, 12.5, 3.25]]);
        let series = parse_series(&bytes).expect("series parses");
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].2, COMP_ELE_FLUX);
        assert_eq!(series[0].1, 12.5);
        assert_eq!(series[1].2, COMP_PRO_P6_FLUX);
        assert_eq!(series[1].1, 3.25);
    }

    #[test]
    fn orbit_roundtrip_holds_and_void_bytes_stay_void() {
        let records = [
            [
                1_743_292_806.057,
                69.35800170898438,
                300.8970031738281,
                866_200.0122070312,
            ],
            [1_743_292_808.0, -12.5, 45.25, 800_000.0],
        ];
        let parsed = parse_orbit(&pack_orbit(&records)).expect("orbit parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed[0],
            OrbitSample {
                t: 1_743_292_806.057,
                lat_deg: 69.35800170898438,
                lon_deg: 300.8970031738281,
                alt_m: 866_200.0122070312,
            }
        );
        assert_eq!(parsed[1].lat_deg, -12.5);
        assert_eq!(parsed[1].lon_deg, 45.25);
        let good = pack_orbit(&records);
        assert!(parse_orbit(&good[..good.len() - 1]).is_none());
        let mut foreign = good.clone();
        foreign[0..4].copy_from_slice(b"XXXX");
        assert!(parse_orbit(&foreign).is_none());
    }
}
