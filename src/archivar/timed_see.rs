pub const COMP_COUNT: u32 = 8;

const NAMES: [&str; COMP_COUNT as usize] = [
    "see_euv_0_1_7nm_irradiance",
    "see_euv_27_34nm_irradiance",
    "see_euv_304_irradiance",
    "see_euv_335_irradiance",
    "see_euv_368_irradiance",
    "see_lyman_alpha_121_5nm_irradiance",
    "see_133_5nm_irradiance",
    "see_145_165nm_irradiance",
];

const VALUE_COLUMNS: [usize; 8] = [5, 7, 9, 11, 13, 15, 17, 19];
const FILL_LIMIT: f64 = -0.5;

fn timestamp(year: i64, month: i64, day: i64, hhmmss: &str) -> Option<f64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hhmmss.len() != 6 {
        return None;
    }
    let hh: i64 = hhmmss.get(0..2)?.parse().ok()?;
    let mm: i64 = hhmmss.get(2..4)?.parse().ok()?;
    let ss: i64 = hhmmss.get(4..6)?.parse().ok()?;
    if !(0..24).contains(&hh) || !(0..60).contains(&mm) || !(0..61).contains(&ss) {
        return None;
    }
    let days = super::lsk::days_from_civil(year, month, day)?;
    Some(days as f64 * 86_400.0 + (hh * 3600 + mm * 60 + ss) as f64)
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let mut records = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 20 {
            continue;
        }
        let (Ok(year), Ok(month), Ok(day)) = (
            cols[0].parse::<i64>(),
            cols[1].parse::<i64>(),
            cols[2].parse::<i64>(),
        ) else {
            continue;
        };
        let Some(unix) = timestamp(year, month, day, cols[3]) else {
            continue;
        };
        let Some(tdb) = lsk.unix_to_tdb(unix) else {
            continue;
        };
        for (idx, col) in VALUE_COLUMNS.iter().enumerate() {
            let Ok(value) = cols[*col].parse::<f64>() else {
                continue;
            };
            if value <= FILL_LIMIT || !value.is_finite() {
                continue;
            }
            records.push((tdb, value, idx as u32));
        }
    }
    records.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    records.dedup_by(|a, b| a.0 == b.0 && a.2 == b.2);
    if records.is_empty() {
        None
    } else {
        Some(records)
    }
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    NAMES.get(comp as usize).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_excerpt_keeps_all_eight_bands_and_drops_fill() {
        let text = "\
; Data_list: 2026_TIMED_SEE_obs.dat
; Version: 012
2026 01 01 000000 2461041.500000  9.920E-05    1.6  5.507E-04  33.0  3.719E-04  48.2  2.285E-05  20.8  4.432E-05  15.2  6.755E-03  19.4  1.657E-04  19.9  2.886E-03   2.8
2026 01 01 000300 2461041.502083  1.000E-04    1.0  5.000E-04  30.0  3.000E-04  40.0  2.000E-05  20.0  4.000E-05  15.0  6.000E-03  19.0  1.500E-04  19.0  2.800E-03   2.8
2026 01 01 000600 2461041.504167 -1.000E+00  100.0 -1.000E+00 100.0 -1.000E+00 100.0 -1.000E+00 100.0 -1.000E+00 100.0 -1.000E+00 100.0 -1.000E+00 100.0 -1.000E+00 100.0
";
        let recs = parse_series(text).expect("raw ASCII parses");
        assert_eq!(recs.len(), 16);
        assert_eq!(recs[0].2, 0);
        assert!((recs[0].1 - 9.920e-05).abs() < 1e-12);
        assert_eq!(recs[7].2, 7);
        assert!((recs[7].1 - 2.886e-03).abs() < 1e-12);
        assert_eq!(component_name(0), Some("see_euv_0_1_7nm_irradiance"));
        assert_eq!(
            component_name(5),
            Some("see_lyman_alpha_121_5nm_irradiance")
        );
        assert_eq!(component_name(8), None);
    }

    #[test]
    fn wrong_width_lines_stay_unread() {
        assert!(parse_series("2026 01 01 000000 2461041.5 1 2 3\n").is_none());
        assert!(parse_series("XXXX").is_none());
    }
}
