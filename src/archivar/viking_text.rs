use super::units::ymd_to_days;

pub const COMP_RANGE_KM: u32 = 1;
pub const COMP_RANGE_RATE_KM_S: u32 = 2;

const KM_PER_US_RT: f64 = 0.149_896_229;

fn month_index(s: &str) -> Option<u32> {
    let m = match s.to_ascii_uppercase().as_str() {
        "JAN" => 1,
        "FEB" => 2,
        "MAR" => 3,
        "APR" => 4,
        "MAY" => 5,
        "JUN" => 6,
        "JUL" => 7,
        "AUG" => 8,
        "SEP" => 9,
        "OCT" => 10,
        "NOV" => 11,
        "DEC" => 12,
        _ => return None,
    };
    Some(m)
}

fn hms_seconds(s: &str) -> Option<f64> {
    let mut it = s.split(':');
    let h = it.next()?.parse::<f64>().ok()?;
    let m = it.next()?.parse::<f64>().ok()?;
    let sec = it.next()?.parse::<f64>().ok()?;
    if it.next().is_some() {
        return None;
    }
    let out = h * 3600.0 + m * 60.0 + sec;
    if out.is_finite() { Some(out) } else { None }
}

pub fn parse_text(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = t.split_whitespace().collect();
        if f.len() < 9 {
            continue;
        }
        let Some(sc) = f[0].parse::<i64>().ok() else {
            continue;
        };
        if sc != 1 && sc != 2 {
            continue;
        }
        let Some(year) = f[3].parse::<i64>().ok() else {
            continue;
        };
        let Some(month) = month_index(f[4]) else {
            continue;
        };
        let Some(day) = f[5].parse::<u32>().ok() else {
            continue;
        };
        let Some(secs) = hms_seconds(f[6]) else {
            continue;
        };
        let Some(days) = ymd_to_days(year, month, day) else {
            continue;
        };
        let unix = days as f64 * 86400.0 + secs;
        let Some(value) = f[7].parse::<f64>().ok() else {
            continue;
        };
        if !unix.is_finite() || !value.is_finite() {
            continue;
        }
        let comp = if f.len() >= 10 {
            COMP_RANGE_RATE_KM_S
        } else {
            COMP_RANGE_KM
        };
        out.push((unix, KM_PER_US_RT * value, comp));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(data: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let rows = parse_text(data)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::new();
    for (unix, value, comp) in rows {
        let Some(t) = lsk.unix_to_tdb(unix) else {
            continue;
        };
        out.push((t, value, comp));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGE: &[u8] =
        b"# Viking lander range data\n#\n 1 43 43 1976 JUL 21 07:58:52   2285395397.612   .047\n";
    const DIFFERENCED: &[u8] =
        b"# Viking Lander Differenced Range\n 1 43 43 1976 JUL 21 07:15:32    18.4601646559   1.33   60.0\n";

    #[test]
    fn range_text_becomes_one_way_km() {
        let rows = parse_text(RANGE).expect("range parses");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].2, COMP_RANGE_KM);
        assert!((rows[0].1 / 1.0e6 - 342.6).abs() < 1.0, "{}", rows[0].1);
    }

    #[test]
    fn differenced_text_becomes_range_rate() {
        let rows = parse_text(DIFFERENCED).expect("differenced parses");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].2, COMP_RANGE_RATE_KM_S);
        assert!((rows[0].1 / 1.0 - 2.767).abs() < 0.01, "{}", rows[0].1);
    }

    #[test]
    fn raw_series_carries_both_components() {
        let mut raw = RANGE.to_vec();
        raw.extend_from_slice(DIFFERENCED);
        let rows = parse_series(&raw).expect("raw text parses");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|r| r.2 == COMP_RANGE_KM));
        assert!(rows.iter().any(|r| r.2 == COMP_RANGE_RATE_KM_S));
        assert!(parse_series(b"XXXX").is_none());
    }
}
