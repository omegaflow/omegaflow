use crate::archivar::bzip2;

pub struct HsdFile {
    pub blocks: Vec<(u8, usize)>,
    pub columns: u16,
    pub lines: u16,
    pub bits_per_pixel: Option<u16>,
    pub obs_start_mjd: Option<f64>,
    pub pixel_values: Vec<u16>,
    pub calibration: Vec<CalibrationBand>,
    pub inter_calib: Option<InterCalibration>,
}

pub struct CalibrationBand {
    pub band: u16,
    pub central_wavelength_um: Option<f64>,
    pub valid_bits: Option<u16>,
    pub error_pixels: Option<u16>,
    pub outside_scan_pixels: Option<u16>,
    pub gain: Option<f64>,
    pub offset: Option<f64>,
}

pub struct InterCalibration {
    pub intercept: Option<f64>,
    pub slope: Option<f64>,
    pub quadratic: Option<f64>,
}

fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(off..off + 2)?.try_into().ok()?))
}

fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn le_f64(b: &[u8], off: usize) -> Option<f64> {
    Some(f64::from_le_bytes(b.get(off..off + 8)?.try_into().ok()?))
}

fn valid_mjd(v: f64) -> Option<f64> {
    if v.is_finite() && (30_000.0..=100_000.0).contains(&v) {
        Some(v)
    } else {
        None
    }
}

fn parse_calibration(content: &[u8]) -> Option<CalibrationBand> {
    let band = le_u16(content, 0)?;
    Some(CalibrationBand {
        band,
        central_wavelength_um: le_f64(content, 2),
        valid_bits: le_u16(content, 10),
        error_pixels: le_u16(content, 12),
        outside_scan_pixels: le_u16(content, 14),
        gain: le_f64(content, 16),
        offset: le_f64(content, 24),
    })
}

fn parse_inter_calibration(content: &[u8]) -> Option<InterCalibration> {
    Some(InterCalibration {
        intercept: le_f64(content, 0),
        slope: le_f64(content, 8),
        quadratic: le_f64(content, 16),
    })
}

pub fn parse_hsd(data: &[u8]) -> Option<HsdFile> {
    let decompressed;
    let bytes: &[u8] = if data.starts_with(b"BZh") {
        decompressed = bzip2::decompress(data)?;
        &decompressed
    } else {
        data
    };

    let mut blocks = Vec::new();
    let mut columns = None;
    let mut lines = None;
    let mut bits_per_pixel = None;
    let mut total_header_length = None;
    let mut obs_start_mjd = None;
    let mut calibration = Vec::new();
    let mut inter_calib = None;

    let mut offset = 0usize;
    loop {
        if offset + 3 > bytes.len() {
            break;
        }
        let block_type = bytes[offset];
        let block_len = le_u16(bytes, offset + 1)? as usize;
        if block_len < 3 || offset + block_len > bytes.len() {
            break;
        }
        let content = &bytes[offset + 3..offset + block_len];
        match block_type {
            1 => {
                if content.len() >= 8 {
                    obs_start_mjd = le_f64(content, 0).and_then(valid_mjd);
                }
                if content.len() >= 71 {
                    total_header_length = Some(le_u32(content, 67)? as usize);
                }
            }
            2 => {
                if content.len() >= 6 {
                    bits_per_pixel = Some(le_u16(content, 0)?);
                    columns = Some(le_u16(content, 2)?);
                    lines = Some(le_u16(content, 4)?);
                }
            }
            5 => {
                if let Some(cal) = parse_calibration(content) {
                    calibration.push(cal);
                }
            }
            6 => {
                if let Some(ic) = parse_inter_calibration(content) {
                    inter_calib = Some(ic);
                }
            }
            _ => {}
        }
        blocks.push((block_type, block_len));
        offset += block_len;
        if let Some(h) = total_header_length {
            if offset >= h {
                break;
            }
        } else if block_type >= 11 {
            break;
        }
    }

    let columns = columns?;
    let lines = lines?;
    let data_offset = match total_header_length {
        Some(h) => h,
        None => offset,
    };
    let count = columns as usize * lines as usize;
    if data_offset + count * 2 > bytes.len() {
        return None;
    }
    let mut pixel_values = Vec::with_capacity(count);
    for i in 0..count {
        pixel_values.push(le_u16(bytes, data_offset + i * 2)?);
    }

    Some(HsdFile {
        blocks,
        columns,
        lines,
        bits_per_pixel,
        obs_start_mjd,
        pixel_values,
        calibration,
        inter_calib,
    })
}

pub const COMP_RADIANCE: u32 = 0;

const MJD_UNIX_EPOCH_DAYS: f64 = 40_587.0;
const SECONDS_PER_DAY: f64 = 86_400.0;

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_RADIANCE => Some("himawari_ahi_radiance"),
        _ => None,
    }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let hsd = parse_hsd(bytes)?;
    let mjd = hsd.obs_start_mjd?;
    let obs_sec = (mjd - MJD_UNIX_EPOCH_DAYS) * SECONDS_PER_DAY;
    if !obs_sec.is_finite() {
        return None;
    }
    let cal = hsd.calibration.first()?;
    let gain = cal.gain?;
    let offset = cal.offset?;
    if !gain.is_finite() || !offset.is_finite() {
        return None;
    }
    let mut sum = 0.0f64;
    let mut n = 0u32;
    for &count in &hsd.pixel_values {
        if cal.error_pixels == Some(count) || cal.outside_scan_pixels == Some(count) {
            continue;
        }
        let rad = gain * count as f64 + offset;
        if rad.is_finite() && rad > 0.0 {
            sum += rad;
            n += 1;
        }
    }
    if n == 0 {
        return None;
    }
    Some(vec![(obs_sec, sum / n as f64, COMP_RADIANCE)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_fixture(columns: u16, lines: u16, pixels: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();

        out.push(1u8);
        out.extend_from_slice(&282u16.to_le_bytes());
        let mut b1 = vec![0u8; 279];
        b1[0..8].copy_from_slice(&59000.5f64.to_le_bytes());
        let header_len = (282 + 50 + 259) as u32;
        b1[67..71].copy_from_slice(&header_len.to_le_bytes());
        out.extend_from_slice(&b1);

        out.push(2u8);
        out.extend_from_slice(&50u16.to_le_bytes());
        let mut b2 = vec![0u8; 47];
        b2[0..2].copy_from_slice(&16u16.to_le_bytes());
        b2[2..4].copy_from_slice(&columns.to_le_bytes());
        b2[4..6].copy_from_slice(&lines.to_le_bytes());
        out.extend_from_slice(&b2);

        out.push(11u8);
        out.extend_from_slice(&259u16.to_le_bytes());
        out.extend_from_slice(&vec![0u8; 256]);

        for &p in pixels {
            out.extend_from_slice(&p.to_le_bytes());
        }
        out
    }

    fn calibration_content(band: u16, gain: f64, offset: f64) -> Vec<u8> {
        let mut c = vec![0u8; 32];
        c[0..2].copy_from_slice(&band.to_le_bytes());
        c[2..10].copy_from_slice(&0.47063f64.to_le_bytes());
        c[10..12].copy_from_slice(&11u16.to_le_bytes());
        c[12..14].copy_from_slice(&65535u16.to_le_bytes());
        c[14..16].copy_from_slice(&65534u16.to_le_bytes());
        c[16..24].copy_from_slice(&gain.to_le_bytes());
        c[24..32].copy_from_slice(&offset.to_le_bytes());
        c
    }

    fn build_fixture_with_calibration(
        columns: u16,
        lines: u16,
        pixels: &[u16],
        cal: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();

        out.push(1u8);
        out.extend_from_slice(&282u16.to_le_bytes());
        let mut b1 = vec![0u8; 279];
        b1[0..8].copy_from_slice(&59000.5f64.to_le_bytes());
        let cal_block_len = 3 + cal.len();
        let header_len = (282 + 50 + cal_block_len + 259) as u32;
        b1[67..71].copy_from_slice(&header_len.to_le_bytes());
        out.extend_from_slice(&b1);

        out.push(2u8);
        out.extend_from_slice(&50u16.to_le_bytes());
        let mut b2 = vec![0u8; 47];
        b2[0..2].copy_from_slice(&16u16.to_le_bytes());
        b2[2..4].copy_from_slice(&columns.to_le_bytes());
        b2[4..6].copy_from_slice(&lines.to_le_bytes());
        out.extend_from_slice(&b2);

        out.push(5u8);
        out.extend_from_slice(&(cal_block_len as u16).to_le_bytes());
        out.extend_from_slice(cal);

        out.push(11u8);
        out.extend_from_slice(&259u16.to_le_bytes());
        out.extend_from_slice(&vec![0u8; 256]);

        for &p in pixels {
            out.extend_from_slice(&p.to_le_bytes());
        }
        out
    }

    #[test]
    fn decodes_calibration_block_5() {
        let pixels = [1u16, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let gain = 0.3773583529411764;
        let offset = -7.547167058823528;
        let cal = calibration_content(1, gain, offset);
        let data = build_fixture_with_calibration(4, 3, &pixels, &cal);
        let hsd = parse_hsd(&data).unwrap();
        assert_eq!(hsd.calibration.len(), 1);
        let c = &hsd.calibration[0];
        assert_eq!(c.band, 1);
        assert_eq!(c.valid_bits, Some(11));
        assert_eq!(c.error_pixels, Some(65535));
        assert_eq!(c.outside_scan_pixels, Some(65534));
        assert!((c.central_wavelength_um.unwrap() - 0.47063).abs() < 1e-9);
        assert!((c.gain.unwrap() - gain).abs() < 1e-12);
        assert!((c.offset.unwrap() - offset).abs() < 1e-12);
    }

    #[test]
    fn calibration_absent_without_block_5() {
        let pixels = [1u16, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let data = build_fixture(4, 3, &pixels);
        let hsd = parse_hsd(&data).unwrap();
        assert!(hsd.calibration.is_empty());
    }

    fn build_fixture_with_inter_calib(
        columns: u16,
        lines: u16,
        pixels: &[u16],
        inter_calib: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();

        out.push(1u8);
        out.extend_from_slice(&282u16.to_le_bytes());
        let mut b1 = vec![0u8; 279];
        b1[0..8].copy_from_slice(&59000.5f64.to_le_bytes());
        let inter_calib_block_len = 3 + inter_calib.len();
        let header_len = (282 + 50 + inter_calib_block_len + 259) as u32;
        b1[67..71].copy_from_slice(&header_len.to_le_bytes());
        out.extend_from_slice(&b1);

        out.push(2u8);
        out.extend_from_slice(&50u16.to_le_bytes());
        let mut b2 = vec![0u8; 47];
        b2[0..2].copy_from_slice(&16u16.to_le_bytes());
        b2[2..4].copy_from_slice(&columns.to_le_bytes());
        b2[4..6].copy_from_slice(&lines.to_le_bytes());
        out.extend_from_slice(&b2);

        out.push(6u8);
        out.extend_from_slice(&(inter_calib_block_len as u16).to_le_bytes());
        out.extend_from_slice(inter_calib);

        out.push(11u8);
        out.extend_from_slice(&259u16.to_le_bytes());
        out.extend_from_slice(&vec![0u8; 256]);

        for &p in pixels {
            out.extend_from_slice(&p.to_le_bytes());
        }
        out
    }

    fn inter_calibration_content(intercept: f64, slope: f64, quadratic: f64) -> Vec<u8> {
        let mut c = vec![0u8; 256];
        c[0..8].copy_from_slice(&intercept.to_le_bytes());
        c[8..16].copy_from_slice(&slope.to_le_bytes());
        c[16..24].copy_from_slice(&quadratic.to_le_bytes());
        c
    }

    #[test]
    fn decodes_inter_calibration_block_6() {
        let pixels = [1u16, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let intercept = -1.0e10;
        let slope = 1.0;
        let quadratic = 0.0;
        let content = inter_calibration_content(intercept, slope, quadratic);
        let data = build_fixture_with_inter_calib(4, 3, &pixels, &content);
        let hsd = parse_hsd(&data).unwrap();
        assert!(hsd.calibration.is_empty());
        let ic = hsd.inter_calib.unwrap();
        assert!((ic.intercept.unwrap() - intercept).abs() < 1e-9);
        assert!((ic.slope.unwrap() - slope).abs() < 1e-12);
        assert!((ic.quadratic.unwrap() - quadratic).abs() < 1e-12);
    }

    #[test]
    fn parses_structure() {
        let pixels = [1u16, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let data = build_fixture(4, 3, &pixels);
        let hsd = parse_hsd(&data).unwrap();
        assert_eq!(hsd.columns, 4);
        assert_eq!(hsd.lines, 3);
        assert_eq!(hsd.bits_per_pixel, Some(16));
        assert_eq!(hsd.pixel_values, pixels);
        assert_eq!(hsd.blocks, vec![(1, 282), (2, 50), (11, 259)]);
    }

    fn from_hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn decompresses_bzip2_input() {
        let data = from_hex(
            "425a6839314159265359d0eea83b000011fc04fffc4010010010010000800100082000\
             50a069a19193104aa7ea9e5030d4c9b51aaeee04ddbae23b6f295b5e233e85161694a394\
             061691baca947e2ee48a70a121a1dd5076",
        );
        let hsd = parse_hsd(&data).unwrap();
        assert_eq!(hsd.columns, 4);
        assert_eq!(hsd.lines, 3);
        assert_eq!(
            hsd.pixel_values,
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
        );
        assert_eq!(hsd.blocks, vec![(1, 282), (2, 50), (11, 259)]);
    }

    #[test]
    fn rejects_foreign_bytes() {
        assert!(parse_hsd(b"").is_none());
        assert!(parse_hsd(b"PK\x03\x04").is_none());
        assert!(parse_hsd(b"BZh9").is_none());
    }

    #[test]
    fn rejects_truncated_pixels() {
        let data = build_fixture(4, 3, &[1, 2, 3, 4, 5, 6]);
        assert!(parse_hsd(&data).is_none());
    }

    #[test]
    fn raw_hsd_with_calibration_emits_radiance_mean() {
        let pixels = [100u16, 200, 65535, 65534];
        let cal = calibration_content(1, 0.01, 0.5);
        let data = build_fixture_with_calibration(2, 2, &pixels, &cal);
        let rows = parse_series(&data).expect("raw HSD parses");
        assert_eq!(rows.len(), 1);
        let expected_t = (59000.5 - MJD_UNIX_EPOCH_DAYS) * SECONDS_PER_DAY;
        assert!((rows[0].0 - expected_t).abs() < 1e-6);
        assert!((rows[0].1 - 2.0).abs() < 1e-9);
        assert_eq!(rows[0].2, COMP_RADIANCE);
    }

    #[test]
    fn raw_hsd_without_observation_or_calibration_is_refused() {
        let pixels = [100u16, 200];
        let cal = calibration_content(1, 0.01, 0.5);
        let mut data = build_fixture_with_calibration(2, 1, &pixels, &cal);
        data[3..11].copy_from_slice(&0.0f64.to_le_bytes());
        assert!(parse_series(&data).is_none());
        let no_cal = build_fixture(2, 1, &pixels);
        assert!(parse_series(&no_cal).is_none());
    }
}
