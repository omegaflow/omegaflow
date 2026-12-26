pub const COMP_NORTH: u32 = 0;
pub const COMP_SOUTH: u32 = 1;
pub const COMP_AVG: u32 = 2;

pub const SECONDS_PER_DAY: f64 = 86400.0;

const HEADER: &str = "day_since_epoch\tnorth_t\tsouth_t\tavg_t";

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_NORTH => Some("mdi_polar_north_t"),
        COMP_SOUTH => Some("mdi_polar_south_t"),
        COMP_AVG => Some("mdi_polar_avg_t"),
        _ => None,
    }
}

pub fn write_tsv(records: &[(i64, f64, f64, f64)]) -> Option<String> {
    if records.is_empty() {
        return None;
    }
    let mut out = String::from(HEADER);
    out.push('\n');
    for (day, north, south, avg) in records {
        if !north.is_finite() || !south.is_finite() || !avg.is_finite() {
            return None;
        }
        out.push_str(&format!("{day}\t{north:.17e}\t{south:.17e}\t{avg:.17e}\n"));
    }
    Some(out)
}

pub fn parse_records(text: &str) -> Option<Vec<(i64, f64, f64, f64)>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == HEADER {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != 4 {
            return None;
        }
        let Ok(day) = cells[0].trim().parse::<i64>() else {
            return None;
        };
        let Ok(north) = cells[1].trim().parse::<f64>() else {
            return None;
        };
        let Ok(south) = cells[2].trim().parse::<f64>() else {
            return None;
        };
        let Ok(avg) = cells[3].trim().parse::<f64>() else {
            return None;
        };
        if !north.is_finite() || !south.is_finite() || !avg.is_finite() {
            return None;
        }
        out.push((day, north, south, avg));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let records = parse_records(text)?;
    let mut out = Vec::with_capacity(records.len() * 3);
    for (day, north, south, avg) in records {
        let Some(t) = lsk.unix_to_tdb(day as f64 * SECONDS_PER_DAY) else {
            continue;
        };
        out.push((t, north, COMP_NORTH));
        out.push((t, south, COMP_SOUTH));
        out.push((t, avg, COMP_AVG));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![
            (9700, 2.3e-4, -1.1e-4, 1.7e-4),
            (9728, 1.9e-4, -1.4e-4, 1.65e-4),
        ];
        let text = write_tsv(&records).unwrap();
        assert_eq!(parse_records(&text).unwrap(), records);
        assert_eq!(parse_series(&text).unwrap().len(), 6);
    }

    #[test]
    fn rejects_foreign_bytes() {
        assert!(parse_records("").is_none());
        assert!(parse_records("MDP1").is_none());
        assert!(parse_series("XXXX").is_none());
    }

    #[test]
    fn component_names_carry_the_series_prefix() {
        assert_eq!(component_name(COMP_NORTH), Some("mdi_polar_north_t"));
        assert_eq!(component_name(COMP_SOUTH), Some("mdi_polar_south_t"));
        assert_eq!(component_name(COMP_AVG), Some("mdi_polar_avg_t"));
        assert_eq!(component_name(9), None);
    }
}
