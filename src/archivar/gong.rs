pub const HEADER: &str = "l\tm\tt_tdb_s\trms";

pub fn write_tsv(modes: &[(u32, i32, f64, f64)]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for &(l, m, t, rms) in modes {
        if !t.is_finite() || !rms.is_finite() {
            return None;
        }
        out.push_str(&format!("{l}\t{m}\t{t}\t{rms}\n"));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<(u32, i32, f64, f64)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 4 {
            return None;
        }
        let l = cols[0].trim().parse::<u32>().ok()?;
        let m = cols[1].trim().parse::<i32>().ok()?;
        let t = cols[2].trim().parse::<f64>().ok()?;
        let rms = cols[3].trim().parse::<f64>().ok()?;
        if !t.is_finite() || !rms.is_finite() {
            return None;
        }
        out.push((l, m, t, rms));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let modes = vec![(0u32, 0i32, 100.0, 0.12), (5u32, -3i32, 200.0, 0.07)];
        let text = write_tsv(&modes).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed, modes);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"GNG1x").is_none());
        assert!(parse_tsv(b"GNG1abcdefghijklmnopqrstuvwxyz").is_none());
    }
}
