use crate::archivar::types::C_LIGHT;
use crate::lsk::LeapSeconds;
use std::collections::HashMap;

pub const ZTF_G_LAMBDA_NM: f64 = 472.2;
pub const ZTF_R_LAMBDA_NM: f64 = 634.0;
pub const ZTF_I_LAMBDA_NM: f64 = 788.4;
pub const ZTF_G_BAND_NM: f64 = 150.0;
pub const ZTF_R_BAND_NM: f64 = 170.0;
pub const ZTF_I_BAND_NM: f64 = 210.0;

pub fn band_freq_width(filtercode: &str) -> Option<(f64, f64)> {
    let (lam_nm, band_nm) = match filtercode {
        "zg" => (ZTF_G_LAMBDA_NM, ZTF_G_BAND_NM),
        "zr" => (ZTF_R_LAMBDA_NM, ZTF_R_BAND_NM),
        "zi" => (ZTF_I_LAMBDA_NM, ZTF_I_BAND_NM),
        _ => return None,
    };
    let lam_m = lam_nm * 1e-9;
    let freq = C_LIGHT / lam_m;
    let bin_width = C_LIGHT * (band_nm * 1e-9) / (lam_m * lam_m);
    Some((freq, bin_width))
}

pub fn flux_from_mag(mag: f64) -> f64 {
    10f64.powf(-0.4 * mag)
}

pub fn hjd_to_unix(hjd: f64) -> f64 {
    (hjd - 2440587.5) * 86400.0
}

#[derive(Clone, Debug)]
pub struct ZtfCurve {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub plx_mas: f64,
    pub freq: f64,
    pub bin_width: f64,
    pub samples: Vec<(f64, f32)>,
}

pub struct ZtfRow {
    pub oid: String,
    pub hjd: f64,
    pub mag: f64,
    pub filtercode: String,
    pub ra: f64,
    pub dec: f64,
}

pub fn parse_csv(text: &str) -> Vec<ZtfRow> {
    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return Vec::new();
    };
    let cols: Vec<&str> = header.split(',').map(|c| c.trim()).collect();
    let idx = |name: &str| cols.iter().position(|c| *c == name);
    let (Some(i_oid), Some(i_hjd), Some(i_mag), Some(i_fc), Some(i_ra), Some(i_dec)) = (
        idx("oid"),
        idx("hjd"),
        idx("mag"),
        idx("filtercode"),
        idx("ra"),
        idx("dec"),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        let get = |i: usize| cells.get(i).map(|s| s.trim());
        let Some(oid) = get(i_oid).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(hjd) = get(i_hjd)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        let Some(mag) = get(i_mag)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        let Some(filtercode) = get(i_fc).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(ra) = get(i_ra)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        let Some(dec) = get(i_dec)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        out.push(ZtfRow {
            oid: oid.to_string(),
            hjd,
            mag,
            filtercode: filtercode.to_string(),
            ra,
            dec,
        });
    }
    out
}

struct CurveBuilder {
    ra: f64,
    dec: f64,
    freq: f64,
    bin_width: f64,
    seen: std::collections::HashSet<u64>,
    samples: Vec<(f64, f32)>,
}

pub fn curves_from_csv(text: &str, lsk: &LeapSeconds) -> Vec<ZtfCurve> {
    let mut curves: HashMap<(String, String), CurveBuilder> = HashMap::new();
    for row in parse_csv(text) {
        let Some((freq, bin_width)) = band_freq_width(&row.filtercode) else {
            continue;
        };
        let Some(tdb) = lsk.unix_to_tdb(hjd_to_unix(row.hjd)) else {
            continue;
        };
        let flux = flux_from_mag(row.mag) as f32;
        let key = (row.oid.clone(), row.filtercode.clone());
        let entry = curves.entry(key).or_insert_with(|| CurveBuilder {
            ra: row.ra,
            dec: row.dec,
            freq,
            bin_width,
            seen: std::collections::HashSet::new(),
            samples: Vec::new(),
        });
        if entry.seen.insert(row.hjd.to_bits()) {
            entry.samples.push((tdb, flux));
        }
    }
    let mut out: Vec<ZtfCurve> = Vec::with_capacity(curves.len());
    for (_key, mut b) in curves {
        b.samples
            .sort_by(|a, c| a.0.partial_cmp(&c.0).unwrap_or(std::cmp::Ordering::Equal));
        out.push(ZtfCurve {
            ra_deg: b.ra,
            dec_deg: b.dec,
            plx_mas: 0.0,
            freq: b.freq,
            bin_width: b.bin_width,
            samples: b.samples,
        });
    }
    out.sort_by(|a, b| {
        a.ra_deg
            .partial_cmp(&b.ra_deg)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.dec_deg
                    .partial_cmp(&b.dec_deg)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(
                a.freq
                    .partial_cmp(&b.freq)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lsk() -> LeapSeconds {
        crate::lsk::parse(
            "KPL/LSK\nDELTET/DELTA_T_A       =   32.184\nDELTET/DELTA_AT        = ( 36,   @2015-JAN-1,\n 37,   @2017-JAN-1 )\n",
        )
        .unwrap()
    }

    #[test]
    fn band_mapping_ztf_filters() {
        let (g_f, g_b) = band_freq_width("zg").unwrap();
        assert!((g_f - C_LIGHT / 472.2e-9).abs() / g_f < 1e-12);
        assert!((g_b - C_LIGHT * 150.0e-9 / (472.2e-9 * 472.2e-9)).abs() / g_b < 1e-12);
        let (r_f, _) = band_freq_width("zr").unwrap();
        assert!((r_f - C_LIGHT / 634.0e-9).abs() / r_f < 1e-12);
        let (i_f, _) = band_freq_width("zi").unwrap();
        assert!((i_f - C_LIGHT / 788.4e-9).abs() / i_f < 1e-12);
        assert!(band_freq_width("zg ").is_none());
        assert!(band_freq_width("g").is_none());
        assert!(band_freq_width("").is_none());
    }

    #[test]
    fn flux_from_mag_linear_scale() {
        assert_eq!(flux_from_mag(0.0), 1.0);
        assert!((flux_from_mag(5.0) - 0.01).abs() < 1e-12);
        assert!((flux_from_mag(-2.5) - 10.0).abs() < 1e-10);
    }

    #[test]
    fn hjd_to_unix_carries_j2000_offset() {
        assert_eq!(hjd_to_unix(2440587.5), 0.0);
        assert!((hjd_to_unix(2451545.0) - 946728000.0).abs() < 1e-6);
    }

    #[test]
    fn curves_from_raw_csv_preserve_time_flux_and_bands() {
        let text = "oid,expid,hjd,mjd,mag,magerr,catflags,filtercode,ra,dec,chi\n\
ZTF18aaaaaag,1,58000.5,58000.1,15.2,0.03,0,zg,210.5,30.25,1.0\n\
ZTF18aaaaaag,2,58001.5,58001.1,15.4,0.03,0,zr,210.5,30.25,1.0\n\
ZTF18aaaaaag,3,58001.5,58001.1,15.4,0.03,0,zr,210.5,30.25,1.0\n\
ZTF18bbbbbbb,1,58000.5,58000.1,,0.03,0,zi,211.0,31.0,1.0\n";
        let lsk = lsk();
        let curves = curves_from_csv(text, &lsk);
        assert_eq!(
            curves.len(),
            2,
            "one g and one r curve; duplicate HJD collapses and missing mag is skipped"
        );
        let (freq, width) = band_freq_width("zg").unwrap();
        let g = curves
            .iter()
            .find(|c| c.freq == freq)
            .expect("the g curve is present");
        assert_eq!(g.ra_deg, 210.5);
        assert_eq!(g.dec_deg, 30.25);
        assert_eq!(g.plx_mas, 0.0);
        assert_eq!(g.bin_width, width);
        assert_eq!(g.samples.len(), 1);
        let expected_tdb = lsk.unix_to_tdb(hjd_to_unix(58000.5)).unwrap();
        assert!((g.samples[0].0 - expected_tdb).abs() < 1e-9);
        assert!((g.samples[0].1 - flux_from_mag(15.2) as f32).abs() < 1e-12);
        let r = curves
            .iter()
            .find(|c| c.freq == band_freq_width("zr").unwrap().0)
            .expect("the r curve is present");
        assert_eq!(r.samples.len(), 1, "the duplicate r visit is not repeated");
    }

    #[test]
    fn parse_csv_columns_and_rows() {
        let text = "oid,expid,hjd,mjd,mag,magerr,catflags,filtercode,ra,dec,chi\n\
ZTF18aaaaaag,1,58000.5,58000.1,15.2,0.03,0,zg,210.5,30.25,1.0\n\
ZTF18aaaaaag,2,58001.5,58001.1,15.4,0.03,0,zr,210.5,30.25,1.0\n\
ZTF18bbbbbbb,1,58000.5,58000.1,,0.03,0,zi,211.0,31.0,1.0\n";
        let rows = parse_csv(text);
        assert_eq!(
            rows.len(),
            2,
            "a row without mag is skipped, never fabricated"
        );
        assert_eq!(rows[0].oid, "ZTF18aaaaaag");
        assert_eq!(rows[0].hjd, 58000.5);
        assert_eq!(rows[0].mag, 15.2);
        assert_eq!(rows[0].filtercode, "zg");
        assert_eq!(rows[0].ra, 210.5);
        assert_eq!(rows[1].filtercode, "zr");
    }

    #[test]
    fn parse_csv_absent_columns_returns_void() {
        assert!(parse_csv("oid,mag\nZTF18aaaaaag,15.2\n").is_empty());
        assert!(parse_csv("").is_empty());
    }
}
