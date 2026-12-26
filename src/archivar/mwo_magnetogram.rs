pub const HEADER: &str = "day_unix\tmean_blos_t\tmean_abs_blos_t";

pub const COMP_MEAN: u32 = 0;
pub const COMP_MEAN_ABS: u32 = 1;

pub const SECONDS_PER_DAY: f64 = 86400.0;

pub type Record = (i64, f64, f64);

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_MEAN => Some("mwo_mean_blos_t"),
        COMP_MEAN_ABS => Some("mwo_mean_abs_blos_t"),
        _ => None,
    }
}

pub fn write_tsv(records: &[Record]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for &(d, mean, mean_abs) in records {
        if !mean.is_finite() || !mean_abs.is_finite() {
            return None;
        }
        out.push_str(&format!("{d}\t{mean}\t{mean_abs}\n"));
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
        if cols.len() != 3 {
            return None;
        }
        let d = cols[0].trim().parse::<i64>().ok()?;
        let mean = cols[1].trim().parse::<f64>().ok()?;
        let mean_abs = cols[2].trim().parse::<f64>().ok()?;
        if !mean.is_finite() || !mean_abs.is_finite() {
            return None;
        }
        out.push((d, mean, mean_abs));
    }
    Some(out)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let records = parse_tsv(bytes)?;
    let mut out = Vec::with_capacity(records.len() * 2);
    for (day, mean, mean_abs) in records {
        let Some(t) = lsk.unix_to_tdb(day as f64 * SECONDS_PER_DAY) else {
            continue;
        };
        out.push((t, mean, COMP_MEAN));
        out.push((t, mean_abs, COMP_MEAN_ABS));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![(1013, -2.1e-5, 1.18e-3), (1044, 3.4e-5, 1.21e-3)];
        let text = write_tsv(&records).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()).unwrap(), records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"").is_none());
        assert!(parse_tsv(b"MWO1\t1\t0").is_none());
        assert!(parse_tsv(b"KPP1abcdefghijklmnop").is_none());
    }

    #[test]
    fn component_names_match_the_register_fields() {
        assert_eq!(component_name(COMP_MEAN), Some("mwo_mean_blos_t"));
        assert_eq!(component_name(COMP_MEAN_ABS), Some("mwo_mean_abs_blos_t"));
        assert_eq!(component_name(2), None);
    }
}
