pub const COMP_NORTH: u32 = 0;
pub const COMP_SOUTH: u32 = 1;
pub const COMP_AVG: u32 = 2;

pub const SECONDS_PER_DAY: f64 = 86400.0;

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_NORTH => Some("kpvt_polar_north_t"),
        COMP_SOUTH => Some("kpvt_polar_south_t"),
        COMP_AVG => Some("kpvt_polar_avg_t"),
        _ => None,
    }
}

fn parse_f64(tok: &str) -> Option<f64> {
    let v: f64 = tok.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

pub fn parse_text(text: &str) -> Option<Vec<(i64, f64, f64, f64)>> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .collect();
        if cells.len() < 4 {
            continue;
        }
        let Ok(day) = cells[0].parse::<i64>() else {
            continue;
        };
        let (Some(north), Some(south), Some(avg)) = (
            parse_f64(cells[1]),
            parse_f64(cells[2]),
            parse_f64(cells[3]),
        ) else {
            continue;
        };
        out.push((day, north, south, avg));
    }
    out.sort_by_key(|r| r.0);
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let text = std::str::from_utf8(bytes).ok()?;
    let records = parse_text(text)?;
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
    fn raw_text_carries_polar_fields() {
        let text = "day,north,south,avg\n9700,2.3e-4,-1.1e-4,1.7e-4\n9728,1.9e-4,-1.4e-4,1.65e-4\n";
        let records = parse_text(text).expect("raw text parses");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0], (9700, 2.3e-4, -1.1e-4, 1.7e-4));
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_text("").is_none());
        assert!(parse_text("day,north,south,avg\n").is_none());
        assert!(parse_text("HMP1abcdefghijklmnopqrstuvwxyz012345").is_none());
    }

    #[test]
    fn component_names_carry_the_series_prefix() {
        assert_eq!(component_name(COMP_NORTH), Some("kpvt_polar_north_t"));
        assert_eq!(component_name(COMP_SOUTH), Some("kpvt_polar_south_t"));
        assert_eq!(component_name(COMP_AVG), Some("kpvt_polar_avg_t"));
        assert_eq!(component_name(9), None);
    }
}
