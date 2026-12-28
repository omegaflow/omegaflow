pub const COMP_IHR: u32 = 1;
pub const COMP_MX: u32 = 2;
pub const COMP_MY: u32 = 3;
pub const COMP_MZ: u32 = 4;

pub fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.total_cmp(b));
    let n = vals.len();
    if n.is_multiple_of(2) {
        (vals[n / 2 - 1] + vals[n / 2]) * 0.5
    } else {
        vals[n / 2]
    }
}

pub fn parse_csv(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() < 3 {
            continue;
        }
        let (Ok(t), Ok(v), Ok(c)) = (
            cells[0].trim().parse::<f64>(),
            cells[1].trim().parse::<f64>(),
            cells[2].trim().parse::<u32>(),
        ) else {
            continue;
        };
        if !t.is_finite() || !v.is_finite() || !(COMP_IHR..=COMP_MZ).contains(&c) {
            return None;
        }
        out.push((t, v, c));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    parse_csv(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_csv_keeps_components() {
        let text = "tdb,value,component\n10,60.5,1\n10,9.8,2\n";
        let rows = parse_csv(text.as_bytes()).expect("raw CSV parses");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], (10.0, 60.5, COMP_IHR));
        assert_eq!(rows[1], (10.0, 9.8, COMP_MX));
    }

    #[test]
    fn rejects_foreign_or_unknown_component() {
        assert!(parse_csv(b"X").is_none());
        assert!(parse_csv(b"BIDS").is_none());
        assert!(parse_csv(b"1,2,9\n").is_none());
    }

    #[test]
    fn median_keeps_measured_middle() {
        let mut vals = vec![3.0, 1.0, 2.0];
        assert_eq!(median(&mut vals), 2.0);
    }
}
