pub const COMP_EY: u32 = 1;
pub const COMP_EZ: u32 = 2;

const FILL: f64 = -1.0e31;

fn parse_iso(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: i64 = s.get(5..7)?.parse().ok()?;
    let day: i64 = s.get(8..10)?.parse().ok()?;
    let h: i64 = s.get(11..13)?.parse().ok()?;
    let mi: i64 = s.get(14..16)?.parse().ok()?;
    let sec: i64 = s.get(17..19)?.parse().ok()?;
    let days = crate::lsk::days_from_civil(year, month, day)?;
    Some(days as f64 * 86400.0 + h as f64 * 3600.0 + mi as f64 * 60.0 + sec as f64)
}

fn parse_value(cell: &str) -> Option<f64> {
    let v: f64 = cell.trim().parse().ok()?;
    if v.is_finite() && v != FILL {
        Some(v)
    } else {
        None
    }
}

pub fn parse_csv(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 4 {
            continue;
        }
        let Some(unix) = parse_iso(parts[0].trim()) else {
            continue;
        };
        let Some(t) = lsk.unix_to_tdb(unix) else {
            continue;
        };
        if let Some(v) = parse_value(parts[2]) {
            out.push((t, v, COMP_EY));
        }
        if let Some(v) = parse_value(parts[3]) {
            out.push((t, v, COMP_EZ));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_table(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 3 {
            continue;
        }
        let Ok(t) = parts[0].trim().parse::<f64>() else {
            continue;
        };
        if !t.is_finite() {
            continue;
        }
        if let Some(v) = parse_value(parts[1]) {
            out.push((t, v, COMP_EY));
        }
        if let Some(v) = parse_value(parts[2]) {
            out.push((t, v, COMP_EZ));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    parse_csv(text).or_else(|| parse_table(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_amda_csv_carries_ey_and_ez() {
        let text =
            "time,bi,ey,ez\n2020-06-15T00:00:00Z,0,2.5,-1.5\n2020-06-15T00:00:10Z,0,-1e31,-3.0\n";
        let rows = parse_csv(text).expect("raw CSV parses");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].2, COMP_EY);
        assert_eq!(rows[1].2, COMP_EZ);
        assert_eq!(rows[2].2, COMP_EZ);
    }

    #[test]
    fn table_csv_keeps_tdb_and_components() {
        let text = "10,2.5,-1.5\n20,-3.0,-1e31\n";
        let rows = parse_table(text).expect("table parses");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], (10.0, 2.5, COMP_EY));
        assert_eq!(rows[1], (10.0, -1.5, COMP_EZ));
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_series(b"X").is_none());
        assert!(parse_series(b"RPW1abc").is_none());
        assert!(parse_csv("time,bi,ey,ez\n").is_none());
    }
}
