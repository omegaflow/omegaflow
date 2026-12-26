pub const DES_Y6_DESIG_BYTES: usize = 12;
pub const DES_Y6_EPOCH_JD: f64 = 2457389.0;
pub const AU_M: f64 = 1.495978707e11;
pub const AU_YR_TO_M_S: f64 = 1.495978707e11 / 31557600.0;
const RECORD_BYTES: usize = 611;

#[derive(Clone, Copy, Debug)]
pub struct DesY6Rec {
    pub desig: [u8; DES_Y6_DESIG_BYTES],
    pub epoch_jd: f64,
    pub x_m: f64,
    pub y_m: f64,
    pub z_m: f64,
    pub vx_ms: f64,
    pub vy_ms: f64,
    pub vz_ms: f64,
    pub sigma_m: f64,
}

fn field_f64(line: &[u8], lo: usize, hi: usize) -> Option<f64> {
    let s = std::str::from_utf8(line.get(lo..hi)?).ok()?;
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn parse_catalog_line(line: &[u8]) -> Option<DesY6Rec> {
    if line.len() < RECORD_BYTES {
        return None;
    }
    let mut desig = [b' '; DES_Y6_DESIG_BYTES];
    desig.copy_from_slice(&line[0..12]);
    let x_au = field_f64(line, 243, 252)?;
    let y_au = field_f64(line, 253, 263)?;
    let z_au = field_f64(line, 264, 274)?;
    let vx = field_f64(line, 275, 284)?;
    let vy = field_f64(line, 285, 294)?;
    let vz = field_f64(line, 295, 304)?;
    let sigxx = field_f64(line, 305, 316)?;
    let sigyy = field_f64(line, 382, 393)?;
    let sigzz = field_f64(line, 446, 457)?;
    let var = sigxx + sigyy + sigzz;
    if !var.is_finite() || var < 0.0 {
        return None;
    }
    let sigma_au = var.sqrt();
    Some(DesY6Rec {
        desig,
        epoch_jd: DES_Y6_EPOCH_JD,
        x_m: x_au * AU_M,
        y_m: y_au * AU_M,
        z_m: z_au * AU_M,
        vx_ms: vx * AU_YR_TO_M_S,
        vy_ms: vy * AU_YR_TO_M_S,
        vz_ms: vz * AU_YR_TO_M_S,
        sigma_m: sigma_au * AU_M,
    })
}

pub fn parse_catalog_tsv(text: &str) -> Vec<DesY6Rec> {
    text.lines()
        .filter_map(|line| parse_catalog_line(line.as_bytes()))
        .collect()
}

pub fn desig_of(rec: &DesY6Rec) -> &str {
    std::str::from_utf8(&rec.desig).unwrap_or("").trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured_line() -> Vec<u8> {
        let mut line = vec![b' '; RECORD_BYTES];
        line[0..9].copy_from_slice(b"2013 RQ98");
        line[243..252].copy_from_slice(b"   40.123");
        line[253..263].copy_from_slice(b" -20.25000");
        line[264..274].copy_from_slice(b"  10.00000");
        line[275..284].copy_from_slice(b"  -1.2345");
        line[285..294].copy_from_slice(b"   2.3456");
        line[295..304].copy_from_slice(b"  -0.0005");
        line[305..316].copy_from_slice(b"   0.001000");
        line[382..393].copy_from_slice(b"   0.002000");
        line[446..457].copy_from_slice(b"   0.002000");
        line
    }

    #[test]
    fn catalog_line_parses_measured_state_and_units() {
        let line = measured_line();
        let rec = parse_catalog_line(&line).expect("the measured row parses");
        assert_eq!(desig_of(&rec), "2013 RQ98");
        assert_eq!(rec.epoch_jd, DES_Y6_EPOCH_JD);
        assert!((rec.x_m - 40.123 * AU_M).abs() < 1e-3);
        assert!((rec.y_m + 20.25 * AU_M).abs() < 1e-3);
        assert!((rec.z_m - 10.0 * AU_M).abs() < 1e-3);
        assert!((rec.vx_ms + 1.2345 * AU_YR_TO_M_S).abs() < 1e-6);
        assert!((rec.sigma_m - 0.005f64.sqrt() * AU_M).abs() < 1e-3);
    }

    #[test]
    fn catalog_tsv_skips_short_lines() {
        let mut text = String::from_utf8(measured_line()).unwrap();
        text.push_str("\nshort header line\n");
        text.push_str(&String::from_utf8(measured_line()).unwrap());
        text.push('\n');
        let recs = parse_catalog_tsv(&text);
        assert_eq!(recs.len(), 2);
        assert_eq!(desig_of(&recs[0]), "2013 RQ98");
    }
}
