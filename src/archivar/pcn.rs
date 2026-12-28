use crate::archivar::{Aperture, FieldConfig};
use crate::lsk::days_from_civil;

pub const COMP_MVM: u32 = 0;

const COLUMNS: &[(u32, &str, &str)] = &[(COMP_MVM, "pcn_mvm", "mV/m")];

#[derive(Clone, Debug, PartialEq)]
pub struct PcnRecord {
    pub t_unix: f64,
    pub lat: f64,
    pub lon: f64,
    pub val: f64,
}

fn header_kv(line: &str) -> Option<(&str, &str)> {
    let s = line.trim().trim_end_matches(['|', ' ', '\r']);
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b' ' && bytes.get(i + 1) == Some(&b' ') {
            let key = s.get(..i)?.trim();
            let value = s.get(i..)?.trim();
            if key.is_empty() || value.is_empty() {
                return None;
            }
            return Some((key, value));
        }
        i += 1;
    }
    None
}

fn header_f64(value: &str) -> Option<f64> {
    value.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn wrap_lon(lon: f64) -> f64 {
    if lon > 180.0 { lon - 360.0 } else { lon }
}

fn parse_date_time(date: &str, time: &str) -> Option<f64> {
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: i64 = d.next()?.parse().ok()?;
    let da: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() {
        return None;
    }
    let mut t = time.split(':');
    let hh: i64 = t.next()?.parse().ok()?;
    let mm: i64 = t.next()?.parse().ok()?;
    let ss: f64 = t.next()?.parse().ok()?;
    if t.next().is_some() || !(0.0..=60.0).contains(&ss) {
        return None;
    }
    let days = days_from_civil(y, mo, da)?;
    Some(days as f64 * 86400.0 + hh as f64 * 3600.0 + mm as f64 * 60.0 + ss)
}

fn pcn_value(token: &str) -> Option<f64> {
    if token.split('.').next() == Some("99999") {
        return None;
    }
    token.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn parse_records(text: &str) -> Option<Vec<PcnRecord>> {
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().find(|l| !l.trim().is_empty())?;
    let (format_key, format_value) = header_kv(first)?;
    if format_key != "Format" || format_value != "IAGA-2002" {
        return None;
    }
    let header_end = lines
        .iter()
        .position(|l| l.trim_start().starts_with("DATE"))?;
    let mut code: Option<&str> = None;
    let mut lat: Option<f64> = None;
    let mut lon: Option<f64> = None;
    for line in &lines[..header_end] {
        let Some((key, value)) = header_kv(line) else {
            continue;
        };
        match key {
            "IAGA Code" => code = Some(value),
            "Geodetic Latitude" => lat = header_f64(value),
            "Geodetic Longitude" => lon = header_f64(value),
            _ => {}
        }
    }
    if code != Some("PCN") {
        return None;
    }
    let (Some(lat), Some(lon)) = (lat, lon) else {
        return None;
    };
    if !(-90.0..=90.0).contains(&lat) {
        return None;
    }
    let lon = wrap_lon(lon);
    if !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let column_line = lines[header_end].trim().trim_end_matches('|').trim_end();
    let tokens: Vec<&str> = column_line.split_whitespace().collect();
    if tokens != ["DATE", "TIME", "DOY", "PCN"] {
        return None;
    }
    let mut out = Vec::new();
    for line in &lines[header_end + 1..] {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split_whitespace().collect();
        if cells.len() != 4 || cells[2].parse::<u32>().is_err() {
            continue;
        }
        let Some(t_unix) = parse_date_time(cells[0], cells[1]) else {
            continue;
        };
        let Some(val) = pcn_value(cells[3]) else {
            continue;
        };
        out.push(PcnRecord {
            t_unix,
            lat,
            lon,
            val,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    COLUMNS
        .iter()
        .map(|(_, name, unit)| FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: (*unit).to_string(),
            freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: Aperture::None,
        })
        .collect()
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_records(text)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        out.push((t, r.val, COMP_MVM));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Format                 IAGA-2002                                    |\n\
IAGA Code              PCN                                                 |\n\
Geodetic Latitude      77.467                                              |\n\
Geodetic Longitude     -69.233                                             |\n\
DATE       TIME       DOY     PCN   |\n\
2015-01-01 00:00:00  1       -0.23\n\
2015-01-01 00:01:00  1       99999.00\n\
2015-01-01 00:02:00  1       -0.28\n";

    #[test]
    fn raw_iaga_parses_and_drops_absent() {
        let recs = parse_records(SAMPLE).expect("IAGA-2002 parses");
        assert_eq!(recs.len(), 2);
        assert!((recs[0].t_unix - 1_420_070_400.0).abs() < 1e-6);
        assert_eq!(recs[0].lat, 77.467);
        assert_eq!(recs[0].lon, -69.233);
        assert_eq!(recs[0].val, -0.23);
        assert_eq!(recs[1].val, -0.28);
        let series = parse_series(SAMPLE).expect("series parses");
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].2, COMP_MVM);
    }

    #[test]
    fn foreign_text_is_void() {
        assert!(parse_records("XXXX").is_none());
        assert!(parse_series("PCN1").is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_MVM), Some("pcn_mvm"));
        assert_eq!(component_name(1), None);
        let fields = declared_fields(60.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "pcn_mvm");
        assert_eq!(fields[0].unit, "mV/m");
    }
}
