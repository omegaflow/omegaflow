pub const CADENCE_HZ: f64 = 1.0;

pub const COMP_GX: u32 = 1;
pub const COMP_GY: u32 = 2;
pub const COMP_GZ: u32 = 3;

pub fn parse_series(data: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let rows = crate::archivar::fits::drs_series(data)?;
    let mut out = Vec::with_capacity(rows.len() * 3);
    for (t, dg) in rows {
        if !t.is_finite() || dg.iter().any(|v| !v.is_finite()) {
            return None;
        }
        out.push((t, dg[0], COMP_GX));
        out.push((t, dg[1], COMP_GY));
        out.push((t, dg[2], COMP_GZ));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(key: &str, value: &str) -> [u8; 80] {
        let mut c = [b' '; 80];
        let k = key.as_bytes();
        let kl = k.len().min(8);
        c[..kl].copy_from_slice(&k[..kl]);
        c[8] = b'=';
        let v = value.as_bytes();
        let vl = v.len().min(20);
        c[10..10 + vl].copy_from_slice(&v[..vl]);
        c
    }

    #[test]
    fn parse_rejects_foreign_bytes() {
        assert!(parse_series(b"X").is_none());
        assert!(parse_series(b"DRSF").is_none());
    }

    #[test]
    fn parse_keeps_fits_header_shape_refused_without_table() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&card("SIMPLE", "T"));
        buf.extend_from_slice(&card("BITPIX", "8"));
        buf.extend_from_slice(&card("NAXIS", "0"));
        buf.extend_from_slice(&card("END", ""));
        while !buf.len().is_multiple_of(2880) {
            buf.extend_from_slice(&[b' '; 80]);
        }
        assert!(parse_series(&buf).is_none());
    }
}
