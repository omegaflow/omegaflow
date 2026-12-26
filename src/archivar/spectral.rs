pub const SPECTRAL_MAGIC: [u8; 2] = [0xCF, 0x86];
pub const SPECTRAL_VERSION: u8 = 0x01;
pub const SPECTRAL_HEADER_BYTES: usize = 15;
pub const SPECTRAL_RECORD_BYTES: usize = 24;

pub const SPECTRAL_NO_BAND: f64 = 0.0;

use crate::archivar::types::C_LIGHT;

pub fn bins_from_lambda_rows(rows: &[(f64, f64, u8)]) -> Vec<(f64, f64, f64)> {
    let valid = |&(l, e, f): &(f64, f64, u8)| {
        f == 0 && l.is_finite() && e.is_finite() && l > 0.0 && e > 0.0
    };
    let mut out = Vec::new();
    for (i, &(lam_nm, e_lam, flag)) in rows.iter().enumerate() {
        if !valid(&(lam_nm, e_lam, flag)) {
            continue;
        }
        let lam_m = lam_nm * 1e-9;
        let freq = C_LIGHT / lam_m;
        let e_nu = e_lam * 1e9 * lam_m * lam_m / C_LIGHT;
        let prev_nu = rows[..i]
            .iter()
            .rev()
            .find(|r| valid(r))
            .map(|&(l, _, _)| C_LIGHT / (l * 1e-9));
        let next_nu = rows[i + 1..]
            .iter()
            .find(|r| valid(r))
            .map(|&(l, _, _)| C_LIGHT / (l * 1e-9));
        let bin_width = match (prev_nu, next_nu) {
            (Some(hi), Some(lo)) => (hi - lo) * 0.5,
            (Some(hi), None) => (hi - freq).abs(),
            (None, Some(lo)) => (freq - lo).abs(),
            (None, None) => 0.0,
        };
        out.push((freq, bin_width, e_nu));
    }
    out
}

pub fn write_spectral_bin(epoch_tdb: f64, bins: &[(f64, f64, f64)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(SPECTRAL_HEADER_BYTES + bins.len() * SPECTRAL_RECORD_BYTES);
    out.extend_from_slice(&SPECTRAL_MAGIC);
    out.push(SPECTRAL_VERSION);
    out.extend_from_slice(&epoch_tdb.to_le_bytes());
    out.extend_from_slice(&(bins.len() as u32).to_le_bytes());
    for &(freq, bin_width, val) in bins {
        out.extend_from_slice(&freq.to_le_bytes());
        out.extend_from_slice(&bin_width.to_le_bytes());
        out.extend_from_slice(&val.to_le_bytes());
    }
    out
}

type SpectralBin = (f64, Vec<(f64, f64, f64)>);

pub fn parse_spectral_bin(bytes: &[u8]) -> Option<SpectralBin> {
    if bytes.len() < SPECTRAL_HEADER_BYTES
        || bytes[0] != SPECTRAL_MAGIC[0]
        || bytes[1] != SPECTRAL_MAGIC[1]
        || bytes[2] != SPECTRAL_VERSION
    {
        return None;
    }
    let epoch = f64::from_le_bytes(bytes[3..11].try_into().ok()?);
    let count = u32::from_le_bytes(bytes[11..15].try_into().ok()?) as usize;
    if !epoch.is_finite() || bytes.len() != SPECTRAL_HEADER_BYTES + count * SPECTRAL_RECORD_BYTES {
        return None;
    }
    let mut bins = Vec::with_capacity(count);
    for i in 0..count {
        let off = SPECTRAL_HEADER_BYTES + i * SPECTRAL_RECORD_BYTES;
        let freq = f64::from_le_bytes(bytes[off..off + 8].try_into().ok()?);
        let bin_width = f64::from_le_bytes(bytes[off + 8..off + 16].try_into().ok()?);
        let val = f64::from_le_bytes(bytes[off + 16..off + 24].try_into().ok()?);
        if !freq.is_finite() || !bin_width.is_finite() || !val.is_finite() {
            return None;
        }
        bins.push((freq, bin_width, val));
    }
    Some((epoch, bins))
}

pub const XP_CSV_HEADER: &str =
    "epoch_tdb,source_id,ra,dec,plx_mas,freq_hz,bin_width_hz,flux";

pub struct XpStar {
    pub source_id: u64,
    pub ra: f64,
    pub dec: f64,
    pub plx_mas: f64,
    pub bins: Vec<(f64, f64, f64)>,
}

pub const XP_GRID_LAM_NM_FIRST: f64 = 400.0;
pub const XP_GRID_LAM_NM_STEP: f64 = 10.0;
pub const XP_GRID_SAMPLES: usize = 41;

pub fn xp_bins_from_flux_array(flux: &[f64]) -> Vec<(f64, f64, f64)> {
    if flux.len() != XP_GRID_SAMPLES {
        return Vec::new();
    }
    let mut rows = Vec::with_capacity(XP_GRID_SAMPLES);
    for (i, &e) in flux.iter().enumerate() {
        let lam_nm = XP_GRID_LAM_NM_FIRST + i as f64 * XP_GRID_LAM_NM_STEP;
        let flag = if e.is_finite() && e > 0.0 { 0 } else { 1 };
        rows.push((lam_nm, e, flag));
    }
    bins_from_lambda_rows(&rows)
}

pub fn write_xp_spectra_csv(epoch_tdb: f64, stars: &[XpStar]) -> String {
    let mut out = String::new();
    out.push_str(XP_CSV_HEADER);
    out.push('\n');
    for s in stars {
        if s.bins.is_empty() {
            out.push_str(&format!(
                "{epoch_tdb},{},{},{},{},,,\n",
                s.source_id, s.ra, s.dec, s.plx_mas
            ));
            continue;
        }
        for &(freq, bin_width, val) in &s.bins {
            out.push_str(&format!(
                "{epoch_tdb},{},{},{},{},{freq},{bin_width},{val}\n",
                s.source_id, s.ra, s.dec, s.plx_mas
            ));
        }
    }
    out
}

pub fn parse_xp_spectra_csv(text: &str) -> Option<(f64, Vec<XpStar>)> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let header = lines.next()?;
    let cols: Vec<&str> = header.split(',').map(str::trim).collect();
    let idx = |name: &str| cols.iter().position(|c| *c == name);
    let (
        Some(i_epoch),
        Some(i_id),
        Some(i_ra),
        Some(i_dec),
        Some(i_plx),
        Some(i_freq),
        Some(i_width),
        Some(i_flux),
    ) = (
        idx("epoch_tdb"),
        idx("source_id"),
        idx("ra"),
        idx("dec"),
        idx("plx_mas"),
        idx("freq_hz"),
        idx("bin_width_hz"),
        idx("flux"),
    )
    else {
        return None;
    };
    let need = i_epoch
        .max(i_id)
        .max(i_ra)
        .max(i_dec)
        .max(i_plx)
        .max(i_freq)
        .max(i_width)
        .max(i_flux);
    let mut epoch: Option<f64> = None;
    let mut stars: Vec<XpStar> = Vec::new();
    let mut order: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
    let mut saw_row = false;
    for line in lines {
        let cells: Vec<&str> = line.split(',').map(str::trim).collect();
        if cells.len() <= need {
            return None;
        }
        let this_epoch: f64 = cells[i_epoch]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())?;
        match epoch {
            None => epoch = Some(this_epoch),
            Some(prev) if prev == this_epoch => {}
            Some(_) => return None,
        }
        let source_id: u64 = cells[i_id].parse::<u64>().ok()?;
        let ra: f64 = cells[i_ra]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())?;
        let dec: f64 = cells[i_dec]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())?;
        let plx_mas: f64 = cells[i_plx]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())?;
        let (freq_s, width_s, flux_s) = (cells[i_freq], cells[i_width], cells[i_flux]);
        let bin = if freq_s.is_empty() && width_s.is_empty() && flux_s.is_empty() {
            None
        } else {
            let freq: f64 = freq_s
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())?;
            let width: f64 = width_s
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())?;
            let flux: f64 = flux_s
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())?;
            Some((freq, width, flux))
        };
        saw_row = true;
        if let Some(&i) = order.get(&source_id) {
            if stars[i].ra != ra || stars[i].dec != dec || stars[i].plx_mas != plx_mas {
                return None;
            }
            if let Some(b) = bin {
                stars[i].bins.push(b);
            }
        } else {
            let mut bins = Vec::new();
            if let Some(b) = bin {
                bins.push(b);
            }
            order.insert(source_id, stars.len());
            stars.push(XpStar {
                source_id,
                ra,
                dec,
                plx_mas,
                bins,
            });
        }
    }
    if !saw_row {
        return None;
    }
    Some((epoch?, stars))
}

fn is_leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn days_in_month(year: u32, month: u32) -> Option<u32> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if is_leap(year) { 29 } else { 28 }),
        _ => None,
    }
}

pub fn month_middle_unix(year: u32, month: u32) -> Option<f64> {
    if year < 1970 || !(1..=12).contains(&month) {
        return None;
    }
    let mut days: u64 = 0;
    for y in 1970..year {
        days += if is_leap(y) { 366 } else { 365 };
    }
    for m in 1..month {
        let d = days_in_month(year, m)?;
        days += d as u64;
    }
    let mid = days_in_month(year, month)? as f64;
    Some(days as f64 * 86400.0 + mid * 43200.0)
}

pub fn civil_from_days(days: i64) -> Option<(u32, u32, u32)> {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    Some((y as u32, m, d))
}

pub const COLOR_LUT_LEN: usize = 256;

const COLOR_LOCUS: [(f64, f64); 31] = [
    (-0.120, 10700.0),
    (-0.037, 9700.0),
    (0.005, 9300.0),
    (0.068, 8800.0),
    (0.110, 8600.0),
    (0.194, 8100.0),
    (0.320, 7590.0),
    (0.377, 7220.0),
    (0.490, 6820.0),
    (0.587, 6550.0),
    (0.694, 6180.0),
    (0.784, 5930.0),
    (0.823, 5770.0),
    (0.850, 5660.0),
    (0.900, 5480.0),
    (0.983, 5270.0),
    (1.100, 5100.0),
    (1.340, 4600.0),
    (1.530, 4300.0),
    (1.730, 3990.0),
    (1.840, 3850.0),
    (2.090, 3660.0),
    (2.230, 3560.0),
    (2.500, 3430.0),
    (2.940, 3210.0),
    (3.350, 3060.0),
    (3.710, 2930.0),
    (4.160, 2810.0),
    (4.650, 2680.0),
    (4.860, 2570.0),
    (5.100, 2420.0),
];

fn bp_rp_to_teff(ci: f64) -> f64 {
    if ci <= COLOR_LOCUS[0].0 {
        return COLOR_LOCUS[0].1;
    }
    for i in 1..COLOR_LOCUS.len() {
        let b = COLOR_LOCUS[i];
        if ci <= b.0 {
            let a = COLOR_LOCUS[i - 1];
            let t = (ci - a.0) / (b.0 - a.0).max(1e-6);
            return a.1 + t * (b.1 - a.1);
        }
    }
    COLOR_LOCUS[COLOR_LOCUS.len() - 1].1
}

fn teff_to_rgb(teff: f64) -> [f64; 3] {
    let t = teff.clamp(1000.0, 40000.0) / 100.0;
    let (r, g) = if t <= 66.0 {
        (255.0, 99.4708025861 * t.ln() - 161.1195681661)
    } else {
        (
            329.698727446 * (t - 60.0).powf(-0.1332047592),
            288.1221695283 * (t - 60.0).powf(-0.0755148492),
        )
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.5177312231 * (t - 10.0).ln() - 305.0447927307
    };
    [
        r.clamp(0.0, 255.0) / 255.0,
        g.clamp(0.0, 255.0) / 255.0,
        b.clamp(0.0, 255.0) / 255.0,
    ]
}

pub fn color_lut_rgba() -> [[f32; 4]; COLOR_LUT_LEN] {
    let lo = COLOR_LOCUS[0].0;
    let hi = COLOR_LOCUS[COLOR_LOCUS.len() - 1].0;
    let mut lut = [[0.0; 4]; COLOR_LUT_LEN];
    for (i, e) in lut.iter_mut().enumerate() {
        let ci = if i == 0 {
            lo
        } else if i == COLOR_LUT_LEN - 1 {
            hi
        } else {
            lo + (i as f64 + 0.5) * (hi - lo) / COLOR_LUT_LEN as f64
        };
        let rgb = teff_to_rgb(bp_rp_to_teff(ci));
        *e = [rgb[0] as f32, rgb[1] as f32, rgb[2] as f32, 1.0];
    }
    lut
}

const PASSBAND_SENTINEL: f64 = 99.0;

fn passband_table() -> &'static Vec<(f64, f64, f64)> {
    static TABLE: std::sync::OnceLock<Vec<(f64, f64, f64)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| parse_passbands(include_str!("kernels/gaia_edr3_passbands.dat")))
}

pub fn parse_passbands(raw: &str) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 7 {
            continue;
        }
        let (Ok(lambda), Ok(bp), Ok(rp)) = (
            cols[0].parse::<f64>(),
            cols[3].parse::<f64>(),
            cols[5].parse::<f64>(),
        ) else {
            continue;
        };
        if !lambda.is_finite() || !bp.is_finite() || !rp.is_finite() {
            continue;
        }
        let bp = if bp >= PASSBAND_SENTINEL { 0.0 } else { bp };
        let rp = if rp >= PASSBAND_SENTINEL { 0.0 } else { rp };
        out.push((lambda, bp, rp));
    }
    out
}

fn passband_at(table: &[(f64, f64, f64)], lam_nm: f64) -> (f64, f64) {
    let (first, last) = (table[0], table[table.len() - 1]);
    if lam_nm <= first.0 {
        return (first.1, first.2);
    }
    if lam_nm >= last.0 {
        return (last.1, last.2);
    }
    let idx = table.partition_point(|&(l, _, _)| l < lam_nm);
    let (l0, b0, r0) = table[idx - 1];
    let (l1, b1, r1) = table[idx];
    let t = (lam_nm - l0) / (l1 - l0);
    (b0 + t * (b1 - b0), r0 + t * (r1 - r0))
}

const H_PLANCK: f64 = 6.626_070_15e-34;
const K_BOLTZMANN: f64 = 1.380_649e-23;

fn planck_photon_weight(lam_nm: f64, t: f64) -> f64 {
    let lam_m = lam_nm * 1e-9;
    let x = H_PLANCK * C_LIGHT / (lam_m * K_BOLTZMANN * t);
    if x > 700.0 {
        return 0.0;
    }
    let w = 1.0 / (lam_m * lam_m * lam_m * lam_m * (x.exp() - 1.0));
    if w.is_finite() { w } else { 0.0 }
}

pub fn bp_rp_to_lambda_nm(ci: f64) -> Option<f64> {
    if !ci.is_finite() {
        return None;
    }
    let t = bp_rp_to_teff(ci);
    if !t.is_finite() || t <= 0.0 {
        return None;
    }
    let mut num = 0.0f64;
    let mut den = 0.0f64;
    for &(lam_nm, bp, rp) in passband_table() {
        let resp = bp + rp;
        if !lam_nm.is_finite() || lam_nm <= 0.0 || !resp.is_finite() || resp <= 0.0 {
            continue;
        }
        let w = planck_photon_weight(lam_nm, t) * resp;
        num += lam_nm * w;
        den += w;
    }
    if !num.is_finite() || !den.is_finite() || den <= 0.0 {
        return None;
    }
    let lam = num / den;
    if lam.is_finite() && lam > 0.0 {
        Some(lam)
    } else {
        None
    }
}

pub fn sed_to_bp_rp(bins: &[(f64, f64, f64)], ebv: Option<f64>) -> Option<f64> {
    let table = passband_table();
    if table.len() < 2 {
        return None;
    }
    let ebv = ebv.filter(|v| v.is_finite() && *v > 0.0);
    let mut num_bp = 0.0f64;
    let mut num_rp = 0.0f64;
    for &(freq, bin_width, val) in bins {
        if !freq.is_finite() || !bin_width.is_finite() || !val.is_finite() {
            continue;
        }
        if freq <= 0.0 || val <= 0.0 {
            continue;
        }
        let lam_nm = C_LIGHT / freq * 1e9;
        let mut scaled = val;
        if let Some(ebv) = ebv {
            let Some(a_over_av) = extinction_at(lam_nm) else {
                continue;
            };
            scaled *= 10.0f64.powf(0.4 * CCM89_RV * ebv * a_over_av);
        }
        let (sbp, srp) = passband_at(table, lam_nm);
        num_bp += scaled * sbp * lam_nm * bin_width;
        num_rp += scaled * srp * lam_nm * bin_width;
    }
    if !num_bp.is_finite() || !num_rp.is_finite() || num_bp <= 0.0 || num_rp <= 0.0 {
        return None;
    }
    Some(-2.5 * (num_bp / num_rp).log10())
}

pub fn band_overlap(freq: f64, bin_width: f64, lo: f64, hi: f64) -> bool {
    if !freq.is_finite() || !bin_width.is_finite() || !lo.is_finite() || !hi.is_finite() {
        return false;
    }
    if freq <= 0.0 {
        return false;
    }
    let half = (bin_width * 0.5).abs();
    let band_lo = freq - half;
    let band_hi = freq + half;
    band_hi >= lo && band_lo <= hi
}

pub fn color_for_ci(ci: f64) -> [f32; 4] {
    if ci == 0.0 {
        return [1.0, 1.0, 1.0, 1.0];
    }
    let lut = color_lut_rgba();
    let lo = COLOR_LOCUS[0].0;
    let hi = COLOR_LOCUS[COLOR_LOCUS.len() - 1].0;
    if ci <= lo {
        return lut[0];
    }
    if ci >= hi {
        return lut[COLOR_LUT_LEN - 1];
    }
    let idx = ((ci - lo) / (hi - lo) * COLOR_LUT_LEN as f64) as usize;
    lut[idx.min(COLOR_LUT_LEN - 1)]
}

pub fn color_lut_bounds() -> (f32, f32) {
    (
        COLOR_LOCUS[0].0 as f32,
        COLOR_LOCUS[COLOR_LOCUS.len() - 1].0 as f32,
    )
}

pub fn color_lut_wire() -> Vec<u8> {
    let (lo, hi) = color_lut_bounds();
    let lut = color_lut_rgba();
    let mut out = Vec::with_capacity(8 + lut.len() * 16);
    out.extend_from_slice(&lo.to_le_bytes());
    out.extend_from_slice(&hi.to_le_bytes());
    for texel in lut.iter() {
        for c in texel.iter() {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

fn extinction_table() -> &'static Vec<(f64, f64)> {
    static TABLE: std::sync::OnceLock<Vec<(f64, f64)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| parse_extinction(include_str!("kernels/ccm89_rv31.dat")))
}

pub const CCM89_RV: f64 = 3.1;

pub fn parse_extinction(raw: &str) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = t.split_whitespace().collect();
        if cols.len() < 2 {
            continue;
        }
        let (Ok(lam), Ok(av)) = (cols[0].parse::<f64>(), cols[1].parse::<f64>()) else {
            continue;
        };
        if !lam.is_finite() || !av.is_finite() || lam <= 0.0 || av <= 0.0 {
            continue;
        }
        out.push((lam, av));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

pub fn extinction_at(lam_nm: f64) -> Option<f64> {
    let table = extinction_table();
    if table.len() < 2 || !lam_nm.is_finite() || lam_nm <= 0.0 {
        return None;
    }
    let (first, last) = (table[0], table[table.len() - 1]);
    if lam_nm <= first.0 {
        return Some(first.1);
    }
    if lam_nm >= last.0 {
        return Some(last.1);
    }
    let idx = table.partition_point(|&(l, _)| l < lam_nm);
    let (l0, a0) = table[idx - 1];
    let (l1, a1) = table[idx];
    let t = (lam_nm - l0) / (l1 - l0);
    Some(a0 + t * (a1 - a0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bins_convert_lambda_to_frequency() {
        let rows = [(100.0, 1.0, 0), (200.0, 2.0, 0), (400.0, 3.0, 0)];
        let bins = bins_from_lambda_rows(&rows);
        assert_eq!(bins.len(), 3);
        let (f, w, v) = bins[1];
        let lam_m = 200e-9;
        assert!((f - C_LIGHT / lam_m).abs() / f < 1e-12);
        assert!((v - 2.0 * 1e9 * lam_m * lam_m / C_LIGHT).abs() / v < 1e-12);
        let nu_prev = C_LIGHT / 100e-9;
        let nu_next = C_LIGHT / 400e-9;
        let w_mid = (nu_prev - nu_next) * 0.5;
        assert!((w - w_mid).abs() / w_mid < 1e-12);
        let (_, w_first, _) = bins[0];
        let (_, w_last, _) = bins[2];
        let w_first_expected = C_LIGHT / 100e-9 - C_LIGHT / 200e-9;
        let w_last_expected = C_LIGHT / 200e-9 - C_LIGHT / 400e-9;
        assert!((w_first - w_first_expected).abs() / w_first_expected < 1e-12);
        assert!((w_last - w_last_expected).abs() / w_last_expected < 1e-12);
    }

    #[test]
    fn bins_drop_invalid_rows() {
        let rows = [
            (100.0, 1.0, 1),
            (200.0, -2.0, 0),
            (400.0, f64::NAN, 0),
            (800.0, f64::INFINITY, 0),
            (0.0, 1.0, 0),
            (300.0, 3.0, 0),
        ];
        let bins = bins_from_lambda_rows(&rows);
        assert_eq!(bins.len(), 1);
        assert!((bins[0].0 - C_LIGHT / 300e-9).abs() / bins[0].0 < 1e-12);
        assert_eq!(bins[0].1, 0.0);
    }

    #[test]
    fn bin_roundtrip() {
        let bins = vec![(5.0e14, 1.0e14, 2.5e-14), (5.5e14, 1.0e14, 2.0e-14)];
        let bytes = write_spectral_bin(1781488800.0, &bins);
        assert_eq!(bytes.len(), 15 + 48);
        let (epoch, parsed) = parse_spectral_bin(&bytes).unwrap();
        assert_eq!(epoch, 1781488800.0);
        assert_eq!(parsed, bins);
    }

    #[test]
    fn parse_refuses_malformed() {
        assert!(parse_spectral_bin(&[0xCF, 0x86, 0x01]).is_none());
        assert!(
            parse_spectral_bin(&[0xCF, 0x86, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_none()
        );
        let mut bytes = write_spectral_bin(0.0, &[(1.0, 2.0, 3.0)]);
        bytes[14] = 2;
        assert!(parse_spectral_bin(&bytes).is_none());
        let truncated = write_spectral_bin(0.0, &[(1.0, 2.0, 3.0)]);
        assert!(parse_spectral_bin(&truncated[..20]).is_none());
    }

    #[test]
    fn month_middle_known_value() {
        let unix = month_middle_unix(2026, 6).unwrap();
        assert_eq!(unix, 1781568000.0);
        assert!(month_middle_unix(1969, 12).is_none());
        assert!(month_middle_unix(2026, 13).is_none());
    }

    #[test]
    fn color_lut_entries_finite_in_unit_range() {
        let lut = color_lut_rgba();
        assert_eq!(lut.len(), COLOR_LUT_LEN);
        for e in lut {
            for v in e {
                assert!(v.is_finite(), "LUT entry non-finite: {e:?}");
            }
            assert!(e[3] == 1.0);
            for v in &e[..3] {
                assert!(*v >= 0.0 && *v <= 1.0, "RGB outside unit range: {e:?}");
            }
        }
    }

    #[test]
    fn color_lut_ends_match_locus_clamps() {
        let lut = color_lut_rgba();
        let first = teff_to_rgb(bp_rp_to_teff(COLOR_LOCUS[0].0));
        let last = teff_to_rgb(bp_rp_to_teff(COLOR_LOCUS[COLOR_LOCUS.len() - 1].0));
        for (i, v) in first.iter().enumerate() {
            assert!(
                ((lut[0][i] as f64) - v).abs() < 1e-6,
                "first entry mismatch"
            );
        }
        for (i, v) in last.iter().enumerate() {
            assert!(
                ((lut[255][i] as f64) - v).abs() < 1e-6,
                "last entry mismatch"
            );
        }
    }

    #[test]
    fn parse_passbands_reads_the_embedded_table() {
        let table = parse_passbands(include_str!("kernels/gaia_edr3_passbands.dat"));
        assert_eq!(table.len(), 781);
        assert_eq!(table[0].0, 320.0);
        assert_eq!(table[table.len() - 1].0, 1100.0);
        assert!(
            table
                .iter()
                .all(|&(l, b, r)| l.is_finite() && b.is_finite() && r.is_finite())
        );
        assert!(
            table
                .iter()
                .all(|&(_, b, r)| (0.0..99.0).contains(&b) && (0.0..99.0).contains(&r))
        );
    }

    #[test]
    fn sed_to_bp_rp_returns_none_for_an_empty_spectrum() {
        assert!(sed_to_bp_rp(&[], None).is_none());
    }

    #[test]
    fn sed_to_bp_rp_refuses_a_bin_without_rp_response() {
        let lam_m = 400.0e-9;
        let freq = C_LIGHT / lam_m;
        assert!(sed_to_bp_rp(&[(freq, 1.0e13, 1.0)], None).is_none());
    }

    #[test]
    fn sed_to_bp_rp_rp_dominant_bin_is_positive() {
        let lam_m = 660.0e-9;
        let freq = C_LIGHT / lam_m;
        let ci = sed_to_bp_rp(&[(freq, 1.0e13, 1.0)], None).unwrap();
        assert!(ci.is_finite());
        assert!(ci > 0.0, "red band color {ci}");
    }

    #[test]
    fn sed_to_bp_rp_hot_blackbody_is_bluer_than_cool() {
        let hot = sed_to_bp_rp(&blackbody_bins(10_000.0), None).unwrap();
        let cool = sed_to_bp_rp(&blackbody_bins(3_000.0), None).unwrap();
        assert!(hot < cool, "hot blackbody {hot} vs cool blackbody {cool}");
    }

    #[test]
    fn sed_to_bp_rp_none_ebv_keeps_the_observed_color() {
        let bins = blackbody_bins(6_000.0);
        let observed = sed_to_bp_rp(&bins, None).unwrap();
        let zero = sed_to_bp_rp(&bins, Some(0.0)).unwrap();
        assert_eq!(observed, zero, "E(B-V) = 0 must not deredden");
    }

    #[test]
    fn sed_to_bp_rp_dereddening_moves_the_color_blueward() {
        let bins = blackbody_bins(6_000.0);
        let observed = sed_to_bp_rp(&bins, None).unwrap();
        let half = sed_to_bp_rp(&bins, Some(0.5)).unwrap();
        let full = sed_to_bp_rp(&bins, Some(1.0)).unwrap();
        assert!(
            half < observed,
            "E(B-V)=0.5 color {half} vs observed {observed}"
        );
        assert!(
            full < half,
            "larger E(B-V) must shift further blue: {full} vs {half}"
        );
    }

    #[test]
    fn sed_to_bp_rp_scales_each_bin_by_the_ccm89_factor() {
        let lam_blue = 440.0;
        let lam_red = 700.0;
        let ebv = 0.25;
        let bins = [
            (C_LIGHT / (lam_blue * 1e-9), 1.0e13, 1.0),
            (C_LIGHT / (lam_red * 1e-9), 1.0e13, 1.0),
        ];
        let table = passband_table();
        let (b_bp, b_rp) = passband_at(table, lam_blue);
        let (r_bp, r_rp) = passband_at(table, lam_red);
        let f_blue = 10.0f64.powf(0.4 * CCM89_RV * ebv * extinction_at(lam_blue).unwrap());
        let f_red = 10.0f64.powf(0.4 * CCM89_RV * ebv * extinction_at(lam_red).unwrap());
        let num_bp = f_blue * b_bp * lam_blue + f_red * r_bp * lam_red;
        let num_rp = f_blue * b_rp * lam_blue + f_red * r_rp * lam_red;
        let expected = -2.5 * (num_bp / num_rp).log10();
        let got = sed_to_bp_rp(&bins, Some(ebv)).unwrap();
        assert!(
            (got - expected).abs() < 1e-9,
            "got {got}, expected {expected}"
        );
    }

    #[test]
    fn band_overlap_matches_the_window() {
        assert!(band_overlap(500.0, 20.0, 490.0, 510.0));
        assert!(band_overlap(500.0, 20.0, 505.0, 520.0));
        assert!(!band_overlap(500.0, 20.0, 600.0, 700.0));
        assert!(
            !band_overlap(0.0, 0.0, 0.0, 1.0e15),
            "a point source carries no band"
        );
        assert!(!band_overlap(f64::NAN, 20.0, 0.0, 1.0));
    }

    #[test]
    fn bp_rp_to_lambda_reads_the_passband_shift() {
        let hot = bp_rp_to_lambda_nm(-0.1).unwrap();
        let solar = bp_rp_to_lambda_nm(0.82).unwrap();
        let cool = bp_rp_to_lambda_nm(2.0).unwrap();
        assert!(hot > 320.0 && hot < 1100.0, "hot {hot} nm");
        assert!(solar > 320.0 && solar < 1100.0, "solar {solar} nm");
        assert!(cool > 320.0 && cool < 1100.0, "cool {cool} nm");
        assert!(hot < solar, "a hot star is bluer: {hot} vs {solar}");
        assert!(solar < cool, "a cool star is redder: {solar} vs {cool}");
    }

    #[test]
    fn bp_rp_to_lambda_is_monotone_over_the_locus() {
        let mut prev = f64::NEG_INFINITY;
        for &(ci, _) in COLOR_LOCUS.iter() {
            let lam = bp_rp_to_lambda_nm(ci).unwrap();
            assert!(
                lam >= prev,
                "lambda must not fall with color: {ci} -> {lam} after {prev}"
            );
            prev = lam;
        }
    }

    #[test]
    fn bp_rp_to_lambda_refuses_nonfinite_color() {
        assert!(bp_rp_to_lambda_nm(f64::NAN).is_none());
        assert!(bp_rp_to_lambda_nm(f64::INFINITY).is_none());
    }

    #[test]
    fn color_for_ci_zero_is_white() {
        assert_eq!(color_for_ci(0.0), [1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn color_for_ci_clamps_to_the_lut_ends() {
        let lo = COLOR_LOCUS[0].0;
        let hi = COLOR_LOCUS[COLOR_LOCUS.len() - 1].0;
        assert_eq!(color_for_ci(lo - 1.0), color_lut_rgba()[0]);
        assert_eq!(color_for_ci(hi + 1.0), color_lut_rgba()[COLOR_LUT_LEN - 1]);
    }

    fn cpu_lut_index(ci: f64, lo: f64, hi: f64) -> usize {
        if ci <= lo {
            return 0;
        }
        if ci >= hi {
            return COLOR_LUT_LEN - 1;
        }
        (((ci - lo) / (hi - lo) * COLOR_LUT_LEN as f64) as usize).min(COLOR_LUT_LEN - 1)
    }

    fn gpu_lut_index(ci: f64, lo: f32, hi: f32) -> usize {
        let ci = ci as f32;
        let t = (ci - lo) / (hi - lo) * COLOR_LUT_LEN as f32;
        t.floor().clamp(0.0, (COLOR_LUT_LEN - 1) as f32) as usize
    }

    fn max_adjacent_lut_delta(lut: &[[f32; 4]; COLOR_LUT_LEN]) -> f32 {
        let mut m = 0.0f32;
        for i in 0..COLOR_LUT_LEN - 1 {
            for (a, b) in lut[i][..3].iter().zip(lut[i + 1][..3].iter()) {
                let d = (*b - *a).abs();
                if d > m {
                    m = d;
                }
            }
        }
        m
    }

    #[test]
    fn color_lut_wire_carries_bounds_and_the_exact_lut() {
        let wire = color_lut_wire();
        assert_eq!(wire.len(), 8 + COLOR_LUT_LEN * 16);
        let (lo, hi) = color_lut_bounds();
        assert_eq!(f32::from_le_bytes(wire[0..4].try_into().unwrap()), lo);
        assert_eq!(f32::from_le_bytes(wire[4..8].try_into().unwrap()), hi);
        let lut = color_lut_rgba();
        for (i, texel) in lut.iter().enumerate() {
            for (c, expected) in texel.iter().enumerate() {
                let o = 8 + (i * 4 + c) * 4;
                let got = f32::from_le_bytes(wire[o..o + 4].try_into().unwrap());
                assert_eq!(got, *expected, "wire texel {i} channel {c}");
            }
        }
    }

    #[test]
    fn gpu_lut_index_mirror_matches_color_for_ci() {
        let lut = color_lut_rgba();
        let (lo, hi) = (COLOR_LOCUS[0].0, COLOR_LOCUS[COLOR_LOCUS.len() - 1].0);
        let (lo32, hi32) = color_lut_bounds();
        let tolerance = max_adjacent_lut_delta(&lut) + 1e-6;

        assert_eq!(gpu_lut_index(0.0, lo32, hi32), cpu_lut_index(0.0, lo, hi));
        assert_eq!(gpu_lut_index(lo - 1.0, lo32, hi32), 0);
        assert_eq!(gpu_lut_index(hi + 1.0, lo32, hi32), COLOR_LUT_LEN - 1);

        for k in 0..=2000 {
            let ci = -1.0 + k as f64 * (7.0 / 2000.0);
            let cpu = if ci == 0.0 {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                lut[cpu_lut_index(ci, lo, hi)]
            };
            let gpu = if ci == 0.0 {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                lut[gpu_lut_index(ci, lo32, hi32)]
            };
            for c in 0..4 {
                let d = (gpu[c] - cpu[c]).abs();
                assert!(
                    d <= tolerance,
                    "LUT parity at ci={ci} channel {c}: {d} > {tolerance}"
                );
            }
        }
    }

    #[test]
    fn xp_bins_map_the_fixed_grid() {
        let mut flux = [0.0f64; XP_GRID_SAMPLES];
        flux[0] = 1.0;
        flux[XP_GRID_SAMPLES - 1] = 2.0;
        let bins = xp_bins_from_flux_array(&flux);
        assert_eq!(bins.len(), 2);
        let lam0 = 400e-9;
        assert!((bins[0].0 - C_LIGHT / lam0).abs() / bins[0].0 < 1e-12);
        assert!((bins[0].2 - 1.0 * 1e9 * lam0 * lam0 / C_LIGHT).abs() / bins[0].2 < 1e-12);
        let lam1 = 800e-9;
        assert!((bins[1].0 - C_LIGHT / lam1).abs() / bins[1].0 < 1e-12);
    }

    #[test]
    fn xp_bins_drop_nonpositive_and_reject_wrong_arity() {
        let mut flux = [1.0f64; XP_GRID_SAMPLES];
        flux[10] = -0.5;
        flux[20] = f64::NAN;
        let bins = xp_bins_from_flux_array(&flux);
        assert_eq!(bins.len(), XP_GRID_SAMPLES - 2);
        assert!(xp_bins_from_flux_array(&[1.0; 5]).is_empty());
    }

    #[test]
    fn xp_spectra_roundtrip() {
        let stars = vec![
            XpStar {
                source_id: 424140906078848,
                ra: 45.0,
                dec: 30.0,
                plx_mas: 1.0,
                bins: vec![(5.0e14, 1.0e14, 2.5e-14)],
            },
            XpStar {
                source_id: 1,
                ra: 180.0,
                dec: -60.0,
                plx_mas: 0.5,
                bins: Vec::new(),
            },
        ];
        let csv = write_xp_spectra_csv(1781488800.0, &stars);
        let (epoch, parsed) = parse_xp_spectra_csv(&csv).unwrap();
        assert_eq!(epoch, 1781488800.0);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].source_id, 424140906078848);
        assert_eq!(parsed[0].ra, 45.0);
        assert_eq!(parsed[0].plx_mas, 1.0);
        assert_eq!(parsed[0].bins, stars[0].bins);
        assert!(parsed[1].bins.is_empty());
    }

    #[test]
    fn xp_spectra_csv_refuses_malformed_and_mixed_epochs() {
        assert!(parse_xp_spectra_csv("").is_none());
        assert!(parse_xp_spectra_csv("source_id,ra\n1,2\n").is_none());
        let one = write_xp_spectra_csv(
            0.0,
            &[XpStar {
                source_id: 1,
                ra: 0.0,
                dec: 0.0,
                plx_mas: 0.0,
                bins: vec![(1.0, 2.0, 3.0)],
            }],
        );
        assert!(parse_xp_spectra_csv(&one).is_some());
        let bad = one.replace("0.0,1,0,0,0,", "0.0,1,0,0,0,not_a_number,");
        assert!(parse_xp_spectra_csv(&bad).is_none());
        let mixed = format!(
            "{}{}",
            one,
            "1.0,2,10,20,0.5,4,5,6\n"
        );
        assert!(parse_xp_spectra_csv(&mixed).is_none());
    }

    fn planck_nu(nu: f64, t: f64) -> f64 {
        const H: f64 = 6.626_070_15e-34;
        const K: f64 = 1.380_649e-23;
        let x = H * nu / (K * t);
        if x > 700.0 {
            return 0.0;
        }
        let b = 2.0 * H * nu.powi(3) / (C_LIGHT * C_LIGHT) * 1.0 / (x.exp() - 1.0);
        if b.is_finite() { b } else { 0.0 }
    }

    fn blackbody_bins(t: f64) -> Vec<(f64, f64, f64)> {
        let mut bins = Vec::new();
        let mut lam_nm = 320.0f64;
        while lam_nm <= 1100.0 {
            let lam_m = lam_nm * 1e-9;
            let nu = C_LIGHT / lam_m;
            let dnu = C_LIGHT / (lam_m * lam_m) * 20.0e-9;
            bins.push((nu, dnu, planck_nu(nu, t)));
            lam_nm += 20.0;
        }
        bins
    }

    #[test]
    fn parse_extinction_reads_the_embedded_table() {
        let table = parse_extinction(include_str!("kernels/ccm89_rv31.dat"));
        assert!(table.len() >= 30);
        assert!(
            table.windows(2).all(|w| w[0].0 < w[1].0),
            "must be sorted by lambda"
        );
    }

    #[test]
    fn extinction_is_normalized_at_v() {
        let a = extinction_at(549.45).unwrap();
        assert!(
            (a - 1.0).abs() < 1e-3,
            "A/A_V must be ~1 at the V band, got {}",
            a
        );
    }

    #[test]
    fn extinction_carries_the_2175_bump_and_a_monotone_ir() {
        let bump = extinction_at(217.5).unwrap();
        let optical = extinction_at(550.0).unwrap();
        assert!(
            bump > optical,
            "the 2175 A bump must exceed the optical value"
        );
        let a1000 = extinction_at(1000.0).unwrap();
        let a2000 = extinction_at(2000.0).unwrap();
        let a3000 = extinction_at(3000.0).unwrap();
        assert!(
            a1000 > a2000 && a2000 > a3000,
            "the IR must fall monotonically"
        );
    }

    #[test]
    fn extinction_clamps_to_the_table_ends() {
        let lo = extinction_at(50.0).unwrap();
        let hi = extinction_at(5000.0).unwrap();
        assert!(lo.is_finite() && hi.is_finite() && hi > 0.0);
    }
}
