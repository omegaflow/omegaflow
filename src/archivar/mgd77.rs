#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mgd77Record {
    pub t_utc: f64,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub gravity_mgal: f64,
}

const RECORD_CHARS: usize = 120;

fn field_int(line: &str, from: usize, to: usize) -> Option<i64> {
    let cell = line.get(from - 1..to)?.trim();
    if cell.is_empty() || cell.chars().all(|c| c == '9') {
        return None;
    }
    cell.parse().ok()
}

fn field_f64(line: &str, from: usize, to: usize) -> Option<f64> {
    let cell = line.get(from - 1..to)?.trim();
    if cell.is_empty() || cell.chars().all(|c| c == '9') {
        return None;
    }
    cell.parse().ok()
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn parse_records(bytes: &[u8]) -> Option<Vec<Mgd77Record>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.len() < RECORD_CHARS || !line.starts_with('5') {
            continue;
        }
        let Some(tz) = field_int(line, 10, 12) else {
            continue;
        };
        let (Some(year), Some(month), Some(day), Some(hour)) = (
            field_int(line, 13, 16),
            field_int(line, 17, 18),
            field_int(line, 19, 20),
            field_int(line, 21, 22),
        ) else {
            continue;
        };
        let Some(minutes) = field_f64(line, 23, 27) else {
            continue;
        };
        let (Some(lat), Some(lon), Some(gravity)) = (
            field_f64(line, 28, 35),
            field_f64(line, 36, 44),
            field_f64(line, 91, 97),
        ) else {
            continue;
        };
        let days = days_from_civil(year, month, day);
        let seconds = days as f64 * 86400.0
            + hour as f64 * 3600.0
            + minutes / 1000.0
            - tz as f64 * 3600.0;
        out.push(Mgd77Record {
            t_utc: seconds,
            lat_deg: lat / 100000.0,
            lon_deg: lon / 100000.0,
            gravity_mgal: gravity / 10.0,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(line: &mut [char], from: usize, text: &str) {
        for (i, c) in text.chars().enumerate() {
            line[from - 1 + i] = c;
        }
    }

    #[test]
    fn a_data_record_carries_the_zone_the_position_and_the_gravity() {
        let mut cells = vec![' '; RECORD_CHARS];
        put(&mut cells, 1, "5");
        put(&mut cells, 10, "-3");
        put(&mut cells, 13, "1978");
        put(&mut cells, 17, "10");
        put(&mut cells, 19, "14");
        put(&mut cells, 21, "08");
        put(&mut cells, 23, " 30000");
        put(&mut cells, 28, " 12.34567");
        put(&mut cells, 36, " 123.45678");
        put(&mut cells, 91, "  97950");
        let line: String = cells.into_iter().collect();
        let records = parse_records(line.as_bytes()).expect("records");
        assert_eq!(records.len(), 1);
        let r = records[0];
        assert!((r.lat_deg - 12.34567).abs() < 1e-9);
        assert!((r.lon_deg - 123.45678).abs() < 1e-9);
        assert!((r.gravity_mgal - 9795.0).abs() < 1e-9);
        let days = days_from_civil(1978, 10, 14);
        assert!((r.t_utc - (days as f64 * 86400.0 + 8.0 * 3600.0 + 30.0 + 3.0 * 3600.0)).abs() < 1e-6);
    }
}
