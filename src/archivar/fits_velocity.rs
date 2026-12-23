use crate::archivar::fits::FitsImage;

const JD_UNIX_OFFSET: f64 = 2440587.5;
const SECONDS_PER_DAY: f64 = 86400.0;

pub fn parse_fits(fits: &[u8]) -> Option<Vec<(f64, f64)>> {
    let (image, _) = FitsImage::parse(fits, 0)?;
    if image.bitpix != -64 || image.dims[0] != 2 || image.dims[2] != 1 {
        return None;
    }
    let rows = image.dims[1];
    let mut out = Vec::with_capacity(rows);
    for row in 0..rows {
        let jd = image.value_f64(fits, [0, row, 0])?;
        let velocity = image.value_f64(fits, [1, row, 0])?;
        if !jd.is_finite() || !velocity.is_finite() {
            continue;
        }
        if velocity == 0.0 {
            continue;
        }
        out.push(((jd - JD_UNIX_OFFSET) * SECONDS_PER_DAY, velocity));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(fits: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    parse_fits(fits).map(|rows| rows.into_iter().map(|(t, v)| (t, v, 0)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(key: &str, value: &str) -> String {
        format!("{:<80}", format!("{key:<8}= {value:>20}"))
    }

    fn fits(rows: &[(f64, f64)]) -> Vec<u8> {
        let mut header = String::new();
        header.push_str(&card("SIMPLE", "T"));
        header.push_str(&card("BITPIX", "-64"));
        header.push_str(&card("NAXIS", "2"));
        header.push_str(&card("NAXIS1", "2"));
        header.push_str(&card("NAXIS2", &rows.len().to_string()));
        header.push_str(&format!("{:<80}", "END"));
        while !header.len().is_multiple_of(2880) {
            header.push(' ');
        }
        let mut out = header.into_bytes();
        for (jd, v) in rows {
            out.extend_from_slice(&jd.to_be_bytes());
            out.extend_from_slice(&v.to_be_bytes());
        }
        while !out.len().is_multiple_of(2880) {
            out.push(0);
        }
        out
    }

    #[test]
    fn parses_the_two_column_fits_image() {
        let bytes = fits(&[(2451545.0, -1.25), (2451545.0 + 1.0 / 86400.0, 2.5)]);
        let rows = parse_fits(&bytes).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], (946728000.0, -1.25));
        assert!((rows[1].0 - (946728000.0 + 1.0)).abs() < 1e-4);
        assert_eq!(rows[1].1, 2.5);
    }

    #[test]
    fn skips_zero_fill_rows_and_non_fits_bytes() {
        let bytes = fits(&[(2451545.0, 0.0)]);
        assert!(parse_fits(&bytes).is_none());
        assert!(parse_fits(b"BSV1").is_none());
    }

    #[test]
    fn series_component_zero_is_the_velocity() {
        let bytes = fits(&[(2451545.0, 3.5)]);
        let series = parse_series(&bytes).unwrap();
        assert_eq!(series, vec![(946728000.0, 3.5, 0)]);
    }
}
