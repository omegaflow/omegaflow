use crate::archivar::hapi_csv::parse_iso_seconds;

#[derive(Clone, Debug, PartialEq)]
pub struct GiroRecord {
    pub t_unix: f64,
    pub fof2_mhz: Option<f64>,
    pub cs: Option<i64>,
}

pub fn parse_text(text: &str) -> Vec<GiroRecord> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("# STATUS: ERROR") {
            return Vec::new();
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split_whitespace().collect();
        if cells.len() < 3 {
            continue;
        }
        let Some(t_unix) = parse_iso_seconds(cells[0]) else {
            continue;
        };
        let cs = cells[1].parse::<i64>().ok();
        let fof2_mhz = cells[2]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0);
        if fof2_mhz.is_some() || cs.is_some() {
            out.push(GiroRecord {
                t_unix,
                fof2_mhz,
                cs,
            });
        }
    }
    out
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let records = parse_text(text);
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::new();
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        if let Some(v) = r.fof2_mhz {
            out.push((t, v, 1));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FASTCHAR: &str = "# Time CS foF2 QD\n\
2024-01-01T00:00:00  100  7.2  //\n\
2024-01-01T00:15:00  100  6.8  //\n\
2024-01-01T00:30:00  999  0.0  //\n";
    const ERROR: &str = "# STATUS: ERROR\n# no best value for the requested window\n";

    #[test]
    fn fastchar_rows_carry_time_and_fof2() {
        let records = parse_text(FASTCHAR);
        assert_eq!(records.len(), 3);
        assert_eq!(
            records[0].t_unix,
            parse_iso_seconds("2024-01-01T00:00:00").expect("stamp parses")
        );
        assert_eq!(records[0].fof2_mhz, Some(7.2));
        assert_eq!(records[1].fof2_mhz, Some(6.8));
        assert_eq!(records[0].cs, Some(100));
        assert_eq!(records[2].cs, Some(999));
    }

    #[test]
    fn a_nonphysical_fof2_is_absent_not_zero() {
        let records = parse_text(FASTCHAR);
        assert_eq!(records[2].fof2_mhz, None);
    }

    #[test]
    fn an_error_body_yields_no_records() {
        assert!(parse_text(ERROR).is_empty());
    }

    #[test]
    fn raw_series_carries_only_present_fof2() {
        let rows = parse_series(FASTCHAR.as_bytes()).expect("raw text parses");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].2, 1);
    }

    #[test]
    fn foreign_or_error_text_is_void() {
        assert!(parse_series(b"XXXX").is_none());
        assert!(parse_series(ERROR.as_bytes()).is_none());
    }
}
