pub const FIELDS_PER_RECORD: usize = 7;
pub const HEADER: &str = "c0\tc1\tc2\tc3\tc4\tc5\tc6";

pub fn write_tsv(records: &[[f64; FIELDS_PER_RECORD]]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in records {
        if r.iter().any(|v| !v.is_finite()) {
            return None;
        }
        for (k, v) in r.iter().enumerate() {
            if k > 0 {
                out.push('\t');
            }
            out.push_str(&format!("{v}"));
        }
        out.push('\n');
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<[f64; FIELDS_PER_RECORD]>> {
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
        if cols.len() != FIELDS_PER_RECORD {
            return None;
        }
        let mut r = [0.0f64; FIELDS_PER_RECORD];
        for (k, col) in cols.iter().enumerate() {
            let v = col.trim().parse::<f64>().ok()?;
            if !v.is_finite() {
                return None;
            }
            r[k] = v;
        }
        out.push(r);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_holds_for_measured_records() {
        let records = [
            [
                1.5396e9, 1.263e8, 7.584e7, 1.445e5, 69.229, -589.718, 1579.287,
            ],
            [
                1.5396e9 + 1.0,
                1.263e8,
                7.584e7,
                1.445e5,
                69.310,
                -589.687,
                1579.239,
            ],
        ];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed, records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"X").is_none());
        assert!(parse_tsv(b"BCM1abc").is_none());
        assert!(parse_tsv(b"c0\tc1\tc2\tc3\tc4\tc5\tc6\n0\t0\t0\t0\t0\t0\n").is_none());
    }
}
