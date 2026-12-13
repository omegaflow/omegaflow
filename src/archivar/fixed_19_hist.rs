use super::lsk::days_from_civil;

fn missing(cell: &str) -> bool {
    if cell == "MM" {
        return true;
    }
    !cell.is_empty() && cell.chars().all(|c| c == '9' || c == '.')
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split_whitespace().collect();
        if cells.len() < 6 {
            continue;
        }
        let year: i64 = cells[0].parse().ok()?;
        let month: i64 = cells[1].parse().ok()?;
        let day: i64 = cells[2].parse().ok()?;
        let hour: i64 = cells[3].parse().ok()?;
        let minute: i64 = cells[4].parse().ok()?;
        let days = days_from_civil(year + 2000, month, day)?;
        let t = (days * 86400 + hour * 3600 + minute * 60) as f64;
        for (index, cell) in cells.iter().enumerate().skip(5) {
            if missing(cell) {
                continue;
            }
            let value: f64 = match cell.parse() {
                Ok(value) => value,
                Err(_) => continue,
            };
            out.push((t, value, index as u32));
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(out)
}
