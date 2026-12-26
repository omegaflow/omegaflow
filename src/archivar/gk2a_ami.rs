pub const HEADER: &str =
    "t_tdb_s\tband_id\tcalib\tband_wavelength\tesun\tkappa0\tcenter_lat\tcenter_lon\trad_mean\trad_std\trad_min\trad_max\tvalid\ttotal";

pub const CALIB_L1B: u8 = 0;
pub const CALIB_GSICS_PENDING: u8 = 1;
pub const CALIB_GSICS: u8 = 2;

pub const COMP_RADIANCE: u32 = 0;

#[derive(Clone, Debug)]
pub struct AmiGranule {
    pub t: f64,
    pub band_id: u8,
    pub calib: u8,
    pub band_wavelength: f32,
    pub esun: f32,
    pub kappa0: f32,
    pub center_lat: f32,
    pub center_lon: f32,
    pub rad_mean: f32,
    pub rad_std: f32,
    pub rad_min: f32,
    pub rad_max: f32,
    pub valid: u32,
    pub total: u32,
}

fn calib_known(calib: u8) -> bool {
    matches!(calib, CALIB_L1B | CALIB_GSICS_PENDING | CALIB_GSICS)
}

fn granule_valid(g: &AmiGranule) -> bool {
    g.t.is_finite()
        && g.band_wavelength.is_finite()
        && g.esun.is_finite()
        && g.kappa0.is_finite()
        && g.center_lat.is_finite()
        && g.center_lon.is_finite()
        && g.rad_mean.is_finite()
        && g.rad_mean > 0.0
        && g.rad_std.is_finite()
        && g.rad_min.is_finite()
        && g.rad_max.is_finite()
        && calib_known(g.calib)
}

pub fn write_tsv(records: &[AmiGranule]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for g in records {
        if !granule_valid(g) {
            return None;
        }
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            g.t,
            g.band_id,
            g.calib,
            g.band_wavelength,
            g.esun,
            g.kappa0,
            g.center_lat,
            g.center_lon,
            g.rad_mean,
            g.rad_std,
            g.rad_min,
            g.rad_max,
            g.valid,
            g.total
        ));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<AmiGranule>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 14 {
            return None;
        }
        let g = AmiGranule {
            t: cols[0].trim().parse::<f64>().ok()?,
            band_id: cols[1].trim().parse::<u8>().ok()?,
            calib: cols[2].trim().parse::<u8>().ok()?,
            band_wavelength: cols[3].trim().parse::<f32>().ok()?,
            esun: cols[4].trim().parse::<f32>().ok()?,
            kappa0: cols[5].trim().parse::<f32>().ok()?,
            center_lat: cols[6].trim().parse::<f32>().ok()?,
            center_lon: cols[7].trim().parse::<f32>().ok()?,
            rad_mean: cols[8].trim().parse::<f32>().ok()?,
            rad_std: cols[9].trim().parse::<f32>().ok()?,
            rad_min: cols[10].trim().parse::<f32>().ok()?,
            rad_max: cols[11].trim().parse::<f32>().ok()?,
            valid: cols[12].trim().parse::<u32>().ok()?,
            total: cols[13].trim().parse::<u32>().ok()?,
        };
        if !granule_valid(&g) {
            return None;
        }
        out.push(g);
    }
    Some(out)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_RADIANCE => Some("gk2a_ami_radiance"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn granule() -> AmiGranule {
        AmiGranule {
            t: 729_777_632.227_242_1,
            band_id: 87,
            calib: CALIB_GSICS,
            band_wavelength: 8.7,
            esun: 0.0,
            kappa0: 0.0,
            center_lat: 0.0,
            center_lon: 128.2,
            rad_mean: 5.56,
            rad_std: 0.5,
            rad_min: 0.1,
            rad_max: 12.0,
            valid: 30_000_000,
            total: 30_250_000,
        }
    }

    #[test]
    fn roundtrip() {
        let g = granule();
        let text = write_tsv(std::slice::from_ref(&g)).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed.len(), 1);
        let b = &parsed[0];
        assert_eq!(b.t, g.t);
        assert_eq!(b.band_id, g.band_id);
        assert_eq!(b.calib, g.calib);
        assert_eq!(b.band_wavelength, g.band_wavelength);
        assert_eq!(b.center_lat, g.center_lat);
        assert_eq!(b.center_lon, g.center_lon);
        assert_eq!(b.rad_mean, g.rad_mean);
        assert_eq!(b.rad_min, g.rad_min);
        assert_eq!(b.rad_max, g.rad_max);
        assert_eq!(b.valid, g.valid);
        assert_eq!(b.total, g.total);
    }

    #[test]
    fn refuses_foreign_text_and_truncated_rows() {
        assert!(parse_tsv(b"GAB1").is_none());
        assert!(parse_tsv(b"XXXX").is_none());
        let text = write_tsv(&[granule()]).unwrap();
        assert!(parse_tsv(format!("{text}\n").as_bytes()).is_none());
    }

    #[test]
    fn refuses_unknown_calibration_and_nonpositive_radiance() {
        let mut g = granule();
        g.calib = 9;
        assert!(write_tsv(&[g]).is_none());
        let mut g = granule();
        g.rad_mean = 0.0;
        assert!(write_tsv(&[g]).is_none());
        let mut g = granule();
        g.rad_mean = f32::NAN;
        assert!(write_tsv(&[g]).is_none());
    }

    #[test]
    fn component_name_maps_radiance() {
        assert_eq!(component_name(COMP_RADIANCE), Some("gk2a_ami_radiance"));
        assert_eq!(component_name(7), None);
    }
}
