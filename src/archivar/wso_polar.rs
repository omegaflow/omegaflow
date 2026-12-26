pub const HEADER: &str = "car_rot\tpolar_north\tpolar_south\tpolar_avg";

pub fn write_tsv(records: &[(i64, f64, f64, f64)]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for &(d, north, south, avg) in records {
        if !north.is_finite() || !south.is_finite() || !avg.is_finite() {
            return None;
        }
        out.push_str(&format!("{d}\t{north}\t{south}\t{avg}\n"));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<(i64, f64, f64, f64)>> {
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
        let d = cols[0].trim().parse::<i64>().ok()?;
        let north = cols[1].trim().parse::<f64>().ok()?;
        let south = cols[2].trim().parse::<f64>().ok()?;
        let avg = cols[3].trim().parse::<f64>().ok()?;
        if !north.is_finite() || !south.is_finite() || !avg.is_finite() {
            return None;
        }
        out.push((d, north, south, avg));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![
            (9300, 8.9e-5, -1.26e-4, 1.08e-4),
            (9400, 7.1e-5, -1.35e-4, 1.03e-4),
        ];
        let text = write_tsv(&records).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()).unwrap(), records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"").is_none());
        assert!(parse_tsv(b"WSP1\t2\t0").is_none());
        assert!(parse_tsv(b"GTS1abcdefgh").is_none());
    }
}
