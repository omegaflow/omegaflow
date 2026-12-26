pub const COMP_195_MEAN: u32 = 0;

pub const SECONDS_PER_DAY: f64 = 86400.0;

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_195_MEAN => Some("soho_eit_195_mean"),
        _ => None,
    }
}

fn parse_f64(tok: &str) -> Option<f64> {
    let v: f64 = tok.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

pub fn parse_text(text: &str) -> Option<Vec<(i64, f64)>> {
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
        if cells.len() < 2 {
            continue;
        }
        let Ok(day) = cells[0].parse::<i64>() else {
            continue;
        };
        let Some(mean) = parse_f64(cells[1]) else {
            continue;
        };
        out.push((day, mean));
    }
    out.sort_by_key(|r| r.0);
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let text = std::str::from_utf8(bytes).ok()?;
    let records = parse_text(text)?;
    let mut out = Vec::with_capacity(records.len());
    for (day, mean) in records {
        let Some(t) = lsk.unix_to_tdb(day as f64 * SECONDS_PER_DAY) else {
            continue;
        };
        out.push((t, mean, COMP_195_MEAN));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_text_carries_eit_mean() {
        let text = "day,mean\n9700,812.25\n9728,799.5\n";
        let records = parse_text(text).expect("raw text parses");
        assert_eq!(records, vec![(9700, 812.25), (9728, 799.5)]);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_text("").is_none());
        assert!(parse_text("day,mean\n").is_none());
        assert!(parse_text("AIA1abcdefghijklmnop").is_none());
    }

    #[test]
    fn component_name_is_the_eit_195_mean() {
        assert_eq!(component_name(COMP_195_MEAN), Some("soho_eit_195_mean"));
        assert_eq!(component_name(1), None);
    }
}
