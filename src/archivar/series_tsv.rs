pub const HEADER: &str = "t_tdb_s\tvalue\tcomponent";

pub fn write_triples(records: &[(f64, f64, u32)]) -> Option<String> {
    if records.is_empty() {
        return None;
    }
    let mut out = String::from(HEADER);
    out.push('\n');
    for (t, value, comp) in records {
        if !t.is_finite() || !value.is_finite() {
            return None;
        }
        out.push_str(&format!("{t:.17e}\t{value:.17e}\t{comp}\n"));
    }
    Some(out)
}

pub fn parse_triples(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == HEADER {
            continue;
        }
        let mut parts = line.split('\t');
        let Some(t_raw) = parts.next() else {
            return None;
        };
        let Some(v_raw) = parts.next() else {
            return None;
        };
        let Some(c_raw) = parts.next() else {
            return None;
        };
        if parts.next().is_some() {
            return None;
        }
        let Ok(t) = t_raw.trim().parse::<f64>() else {
            return None;
        };
        let Ok(v) = v_raw.trim().parse::<f64>() else {
            return None;
        };
        let Ok(c) = c_raw.trim().parse::<u32>() else {
            return None;
        };
        if !t.is_finite() || !v.is_finite() {
            return None;
        }
        out.push((t, v, c));
    }
    if out.is_empty() { None } else { Some(out) }
}
