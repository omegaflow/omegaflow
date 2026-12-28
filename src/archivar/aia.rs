pub const COMP_94: u32 = 0;
pub const COMP_131: u32 = 1;
pub const COMP_171: u32 = 2;
pub const COMP_193: u32 = 3;
pub const COMP_211: u32 = 4;
pub const COMP_304: u32 = 5;
pub const COMP_335: u32 = 6;

pub fn band_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_94 => Some("94"),
        COMP_131 => Some("131"),
        COMP_171 => Some("171"),
        COMP_193 => Some("193"),
        COMP_211 => Some("211"),
        COMP_304 => Some("304"),
        COMP_335 => Some("335"),
        _ => None,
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
        let (Ok(t), Ok(val), Ok(comp)) = (
            cells[0].trim().parse::<f64>(),
            cells[1].trim().parse::<f64>(),
            cells[2].trim().parse::<u32>(),
        ) else {
            continue;
        };
        if !t.is_finite() || !val.is_finite() || band_name(comp).is_none() {
            return None;
        }
        out.push((t, val, comp));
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
    fn raw_csv_roundtrip() {
        let text = "tdb,value,component\n10,2.5e-9,0\n20,3.0e-9,2\n";
        let parsed = parse_csv(text.as_bytes()).expect("raw CSV parses");
        assert_eq!(
            parsed,
            vec![(10.0, 2.5e-9, COMP_94), (20.0, 3.0e-9, COMP_171)]
        );
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_series(b"X").is_none());
        assert!(parse_series(b"AIA1abc").is_none());
    }

    #[test]
    fn rejects_unknown_band() {
        assert!(parse_csv(b"10,1,7\n").is_none());
    }
}
