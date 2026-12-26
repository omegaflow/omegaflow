pub const HEADER: &str = "t_tdb_s\tfreq_hz\tbin_width_hz\tvalue\treceiver";

pub const RECEIVER_RAD1: u32 = 1;
pub const RECEIVER_RAD2: u32 = 2;
pub const RECEIVER_TNR: u32 = 3;

type WindRec = (f64, f64, f64, f64, u32);

pub fn receiver_name(r: u32) -> &'static str {
    match r {
        RECEIVER_RAD1 => "RAD1",
        RECEIVER_RAD2 => "RAD2",
        RECEIVER_TNR => "TNR",
        _ => "unknown",
    }
}

pub fn write_tsv(records: &[WindRec]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for &(t, freq, binw, val, recv) in records {
        if !matches!(recv, RECEIVER_RAD1 | RECEIVER_RAD2 | RECEIVER_TNR)
            || !t.is_finite()
            || !freq.is_finite()
            || !binw.is_finite()
            || !val.is_finite()
        {
            return None;
        }
        out.push_str(&format!("{t}\t{freq}\t{binw}\t{val}\t{recv}\n"));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<WindRec>> {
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
        if cols.len() != 5 {
            return None;
        }
        let t = cols[0].trim().parse::<f64>().ok()?;
        let freq = cols[1].trim().parse::<f64>().ok()?;
        let binw = cols[2].trim().parse::<f64>().ok()?;
        let val = cols[3].trim().parse::<f64>().ok()?;
        let recv = cols[4].trim().parse::<u32>().ok()?;
        if !matches!(recv, RECEIVER_RAD1 | RECEIVER_RAD2 | RECEIVER_TNR)
            || !t.is_finite()
            || !freq.is_finite()
            || !binw.is_finite()
            || !val.is_finite()
        {
            return None;
        }
        out.push((t, freq, binw, val, recv));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![
            (10.0, 1075.0e3, 3.0e3, 1.2e-4, RECEIVER_RAD2),
            (10.0, 1078.0e3, 3.0e3, -0.5e-4, RECEIVER_RAD2),
            (20.0, 40.0e3, 2.0e3, 2.0e-5, RECEIVER_TNR),
        ];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).unwrap();
        assert_eq!(parsed, records);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_tsv(b"X").is_none());
        assert!(parse_tsv(b"WAV1abc").is_none());
    }

    #[test]
    fn rejects_unknown_receiver() {
        assert!(write_tsv(&[(10.0, 1.0e3, 1.0e3, 1.0, 7)]).is_none());
    }
}
