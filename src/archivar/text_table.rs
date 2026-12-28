pub const SERIES_HEADER: &str = "tdb_s\tvalue\tcomp";

pub fn write_series(rows: &[(f64, f64, u32)]) -> Option<String> {
    let mut out = String::from(SERIES_HEADER);
    out.push('\n');
    for &(t, v, c) in rows {
        if !t.is_finite() || !v.is_finite() {
            return None;
        }
        out.push_str(&format!("{t}\t{v}\t{c}\n"));
    }
    Some(out)
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != SERIES_HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            return None;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 3 {
            return None;
        }
        let t = cols[0].trim().parse::<f64>().ok()?;
        let v = cols[1].trim().parse::<f64>().ok()?;
        let c = cols[2].trim().parse::<u32>().ok()?;
        if !t.is_finite() || !v.is_finite() {
            return None;
        }
        out.push((t, v, c));
    }
    Some(out)
}

pub fn write_table(names: &[String], rows: &[Vec<Option<f64>>]) -> Option<String> {
    if names.is_empty()
        || names
            .iter()
            .any(|n| n.is_empty() || n.contains('\t') || n.contains('\n') || n.contains('\r'))
    {
        return None;
    }
    let mut out = names.join("\t");
    out.push('\n');
    for row in rows {
        if row.len() != names.len() {
            return None;
        }
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push('\t');
            }
            if let Some(v) = cell {
                if !v.is_finite() {
                    return None;
                }
                out.push_str(&format!("{v}"));
            }
        }
        out.push('\n');
    }
    Some(out)
}

pub fn parse_table(text: &str) -> Option<(Vec<String>, Vec<Vec<Option<f64>>>)> {
    if !text.ends_with('\n') {
        return None;
    }
    let mut lines = text.lines();
    let header = lines.next()?;
    let header = header.trim_end_matches('\r');
    if header.is_empty() {
        return None;
    }
    let names: Vec<String> = header.split('\t').map(str::to_string).collect();
    if names.iter().any(|n| n.is_empty()) {
        return None;
    }
    let mut rows = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != names.len() {
            return None;
        }
        let mut row = Vec::with_capacity(cols.len());
        for col in cols {
            let t = col.trim();
            if t.is_empty() {
                row.push(None);
                continue;
            }
            let v = t.parse::<f64>().ok()?;
            if !v.is_finite() {
                return None;
            }
            row.push(Some(v));
        }
        rows.push(row);
    }
    Some((names, rows))
}
