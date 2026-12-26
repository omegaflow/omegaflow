pub const HEADER: &str = "day_unix\tch1\tch2\tch3\tflux_26_34_nm\tflux_0_1_50_nm";

pub const COMP_FLUX_26_34: u32 = 0;
pub const COMP_FLUX_0_1_50: u32 = 1;
pub const COMP_CH1: u32 = 2;
pub const COMP_CH2: u32 = 3;
pub const COMP_CH3: u32 = 4;

pub const SECONDS_PER_DAY: f64 = 86400.0;

pub type Record = (i64, f64, f64, f64, f64, f64);

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_FLUX_26_34 => Some("soho_sem_flux_26_34_nm"),
        COMP_FLUX_0_1_50 => Some("soho_sem_flux_0_1_50_nm"),
        COMP_CH1 => Some("soho_sem_ch1_count_rate"),
        COMP_CH2 => Some("soho_sem_ch2_count_rate"),
        COMP_CH3 => Some("soho_sem_ch3_count_rate"),
        _ => None,
    }
}

pub fn write_tsv(records: &[Record]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for &(d, ch1, ch2, ch3, f2634, f0150) in records {
        if !ch1.is_finite()
            || !ch2.is_finite()
            || !ch3.is_finite()
            || !f2634.is_finite()
            || !f0150.is_finite()
        {
            return None;
        }
        out.push_str(&format!("{d}\t{ch1}\t{ch2}\t{ch3}\t{f2634}\t{f0150}\n"));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<Record>> {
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
        if cols.len() != 6 {
            return None;
        }
        let d = cols[0].trim().parse::<i64>().ok()?;
        let ch1 = cols[1].trim().parse::<f64>().ok()?;
        let ch2 = cols[2].trim().parse::<f64>().ok()?;
        let ch3 = cols[3].trim().parse::<f64>().ok()?;
        let f2634 = cols[4].trim().parse::<f64>().ok()?;
        let f0150 = cols[5].trim().parse::<f64>().ok()?;
        if !ch1.is_finite()
            || !ch2.is_finite()
            || !ch3.is_finite()
            || !f2634.is_finite()
            || !f0150.is_finite()
        {
            return None;
        }
        out.push((d, ch1, ch2, ch3, f2634, f0150));
    }
    Some(out)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let records = parse_tsv(bytes)?;
    let mut out = Vec::with_capacity(records.len() * 5);
    for (day, ch1, ch2, ch3, f2634, f0150) in records {
        let Some(t) = lsk.unix_to_tdb(day as f64 * SECONDS_PER_DAY) else {
            continue;
        };
        out.push((t, f2634, COMP_FLUX_26_34));
        out.push((t, f0150, COMP_FLUX_0_1_50));
        out.push((t, ch1, COMP_CH1));
        out.push((t, ch2, COMP_CH2));
        out.push((t, ch3, COMP_CH3));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Record> {
        vec![
            (9496, 162.07, 11309.39, 130.91, 1.43652e10, 2.92961e10),
            (9497, 160.91, 10584.87, 130.25, 1.42298e10, 2.88664e10),
        ]
    }

    #[test]
    fn roundtrip() {
        let records = sample();
        let text = write_tsv(&records).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()).unwrap(), records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"").is_none());
        assert!(parse_tsv(b"SEM1\t2\t0").is_none());
        assert!(parse_tsv(b"EIT1abcdefghijklmnop").is_none());
    }

    #[test]
    fn component_names_match_the_register_fields() {
        assert_eq!(
            component_name(COMP_FLUX_26_34),
            Some("soho_sem_flux_26_34_nm")
        );
        assert_eq!(
            component_name(COMP_FLUX_0_1_50),
            Some("soho_sem_flux_0_1_50_nm")
        );
        assert_eq!(component_name(COMP_CH1), Some("soho_sem_ch1_count_rate"));
        assert_eq!(component_name(COMP_CH2), Some("soho_sem_ch2_count_rate"));
        assert_eq!(component_name(COMP_CH3), Some("soho_sem_ch3_count_rate"));
        assert_eq!(component_name(5), None);
    }
}
