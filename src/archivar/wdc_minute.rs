use super::lsk::days_from_civil;

pub const ELEMENT_X: u32 = 1;
pub const ELEMENT_Y: u32 = 2;
pub const ELEMENT_Z: u32 = 3;

fn element_code(c: char) -> Option<u32> {
    match c.to_ascii_uppercase() {
        'X' | 'H' => Some(ELEMENT_X),
        'Y' | 'D' => Some(ELEMENT_Y),
        'Z' => Some(ELEMENT_Z),
        _ => None,
    }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.len() < 34 {
            continue;
        }
        let year2: i64 = line.get(12..14)?.trim().parse().ok()?;
        let month: i64 = line.get(14..16)?.trim().parse().ok()?;
        let day: i64 = line.get(16..18)?.trim().parse().ok()?;
        let element = line.get(18..19)?.chars().next()?;
        let hour: i64 = line.get(19..21)?.trim().parse().ok()?;
        let century = line
            .get(25..26)
            .and_then(|s| s.trim().parse::<i64>().ok())?;
        let year = if century > 0 {
            century * 100 + year2
        } else {
            2000 + year2
        };
        let Some(code) = element_code(element) else {
            continue;
        };
        let days = days_from_civil(year, month, day)?;
        let base = days * 86400 + hour * 3600;
        let rest = line.get(34..)?;
        for (minute, chunk) in rest.as_bytes().chunks(6).enumerate() {
            if chunk.len() < 6 || minute >= 60 {
                break;
            }
            let cell = std::str::from_utf8(chunk).ok()?.trim();
            if cell.is_empty() {
                continue;
            }
            let value: f64 = match cell.parse() {
                Ok(value) => value,
                Err(_) => continue,
            };
            out.push((base as f64 + minute as f64 * 60.0, value, code));
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(out)
}
