pub const COMP_FLUX: u32 = 1;
pub const COMP_MAX: u32 = 1;

pub const SECONDS_PER_DAY: f64 = 86400.0;
pub const SFU_PER_WM2_HZ: f64 = 1.0e22;

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_FLUX => Some("solar_f107_flux_sfu"),
        _ => None,
    }
}

fn parse_day_cell(cell: &str) -> Option<i64> {
    let t = cell.trim();
    let (y, m, d) = if let Some((y, rest)) = t.split_once('-') {
        let (m, d) = rest.split_once('-')?;
        (
            y.parse::<i64>().ok()?,
            m.parse::<i64>().ok()?,
            d.parse::<i64>().ok()?,
        )
    } else if t.len() == 8 && t.bytes().all(|b| b.is_ascii_digit()) {
        (
            t[0..4].parse::<i64>().ok()?,
            t[4..6].parse::<i64>().ok()?,
            t[6..8].parse::<i64>().ok()?,
        )
    } else {
        return None;
    };
    crate::lsk::days_from_civil(y, m, d)
}

pub fn parse_text(text: &str) -> Option<Vec<(i64, f64)>> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split_whitespace().collect();
        if cells.len() < 2 {
            continue;
        }
        let Some(day) = parse_day_cell(cells[0]) else {
            continue;
        };
        let value_cell = if cells.len() >= 3 && cells[1].eq_ignore_ascii_case("PENT") {
            cells[2]
        } else {
            cells[1]
        };
        let Ok(sfu) = value_cell.parse::<f64>() else {
            continue;
        };
        if !sfu.is_finite() || sfu <= 0.0 {
            continue;
        }
        out.push((day, sfu / SFU_PER_WM2_HZ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_days(bytes: &[u8]) -> Option<Vec<(i64, f64)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    parse_text(text)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let records = parse_text(text)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len());
    for (day, flux_wm2_hz) in records {
        let Some(t) = lsk.unix_to_tdb(day as f64 * SECONDS_PER_DAY) else {
            continue;
        };
        out.push((t, flux_wm2_hz * SFU_PER_WM2_HZ, COMP_FLUX));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_text_carries_penticton_flux() {
        let text = "19810101 PENT 200.0\n1981-01-02 PENT 150.5\n";
        let records = parse_text(text).expect("raw text parses");
        assert_eq!(records.len(), 2);
        assert!((records[0].1 * SFU_PER_WM2_HZ - 200.0).abs() < 1e-6);
        assert!((records[1].1 * SFU_PER_WM2_HZ - 150.5).abs() < 1e-6);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_text("X").is_none());
        assert!(parse_text("F107abc").is_none());
        assert!(parse_text("").is_none());
    }
}
