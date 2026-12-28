use crate::archivar::{Aperture, FieldConfig, J2000_EPOCH, J2000_UNIX_OFFSET, SECONDS_PER_DAY};
use crate::inflate::zip_members;

pub const PRES_TIME: u8 = 0x01;
pub const PRES_SML: u8 = 0x02;
pub const PRES_AMPLITUDE: u8 = 0x04;
pub const PRES_BAY_DECREASE: u8 = 0x08;
pub const PRES_BAY_DURATION: u8 = 0x10;
pub const PRES_BAY_WIDTH: u8 = 0x20;
pub const PRES_ALL: u8 = 0x3F;

pub const COMP_SML: u32 = 1;
pub const COMP_AMPLITUDE: u32 = 2;
pub const COMP_BAY_DECREASE: u32 = 3;
pub const COMP_BAY_DURATION: u32 = 4;
pub const COMP_BAY_WIDTH: u32 = 5;

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_SML, "mcon_sml_nt", "nT"),
    (COMP_AMPLITUDE, "mcon_amplitude_nt", "nT"),
    (COMP_BAY_DECREASE, "mcon_bay_decrease_nt", "nT"),
    (COMP_BAY_DURATION, "mcon_bay_duration_min", "min"),
    (COMP_BAY_WIDTH, "mcon_bay_width_min", "min"),
];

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

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MconEvent {
    pub present: u8,
    pub jd_utc: f64,
    pub sml: f32,
    pub amplitude: f32,
    pub bay_decrease: f32,
    pub bay_duration: f32,
    pub bay_width: f32,
}

pub fn jd_from_unix(unix_seconds: f64) -> Option<f64> {
    if !unix_seconds.is_finite() {
        return None;
    }
    let jd = J2000_EPOCH + (unix_seconds - J2000_UNIX_OFFSET) / SECONDS_PER_DAY;
    if !jd.is_finite() {
        return None;
    }
    Some(jd)
}

pub fn unix_from_jd(jd_utc: f64) -> Option<f64> {
    if !jd_utc.is_finite() {
        return None;
    }
    let unix = (jd_utc - J2000_EPOCH) * SECONDS_PER_DAY + J2000_UNIX_OFFSET;
    if !unix.is_finite() {
        return None;
    }
    Some(unix)
}

fn cols(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

fn parse_num(cell: Option<&&str>) -> Option<f64> {
    let t = cell?.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_unix(c: &[&str]) -> Option<f64> {
    if c.len() < 6 {
        return None;
    }
    let year: i64 = c[0].parse().ok()?;
    let month: i64 = c[1].parse().ok()?;
    let day: i64 = c[2].parse().ok()?;
    let hour: i64 = c[3].parse().ok()?;
    let minute: i64 = c[4].parse().ok()?;
    let second: i64 = c[5].parse().ok()?;
    let days = crate::archivar::lsk::days_from_civil(year, month, day)?;
    let unix = (days * 86400 + hour * 3600 + minute * 60 + second) as f64;
    if unix.is_finite() { Some(unix) } else { None }
}

fn parse_raw_rows(ftims: &str, fvals: &str, fadd: &str) -> Vec<MconEvent> {
    let vlines: Vec<&str> = fvals.lines().collect();
    let alines: Vec<&str> = fadd.lines().collect();
    let mut out = Vec::new();
    for (i, line) in ftims.lines().enumerate() {
        let tc = cols(line);
        let Some(unix) = parse_unix(&tc) else {
            continue;
        };
        let Some(jd_utc) = jd_from_unix(unix) else {
            continue;
        };
        let mut present = PRES_TIME;
        let (mut sml, mut amplitude) = (0.0f32, 0.0f32);
        let (mut bay_decrease, mut bay_duration, mut bay_width) = (0.0f32, 0.0f32, 0.0f32);
        if let Some(vl) = vlines.get(i) {
            let vc = cols(vl);
            if let Some(v) = parse_num(vc.get(9)) {
                sml = v as f32;
                present |= PRES_SML;
            }
        }
        if let Some(al) = alines.get(i) {
            let ac = cols(al);
            if let Some(v) = parse_num(ac.get(6)) {
                amplitude = v as f32;
                present |= PRES_AMPLITUDE;
            }
            if let Some(v) = parse_num(ac.get(7)) {
                bay_decrease = v as f32;
                present |= PRES_BAY_DECREASE;
            }
            if let Some(v) = parse_num(ac.get(8)) {
                bay_duration = v as f32;
                present |= PRES_BAY_DURATION;
            }
            if let Some(v) = parse_num(ac.get(9)) {
                bay_width = v as f32;
                present |= PRES_BAY_WIDTH;
            }
        }
        if present == PRES_TIME {
            continue;
        }
        out.push(MconEvent {
            present,
            jd_utc,
            sml,
            amplitude,
            bay_decrease,
            bay_duration,
            bay_width,
        });
    }
    out
}

fn member_text(zip: &[u8], needle: &str) -> Option<String> {
    let mut text: Option<String> = None;
    zip_members(zip, |name, data| {
        if text.is_none() && name.ends_with(needle) {
            text = Some(String::from_utf8_lossy(data).into_owned());
        }
    });
    text
}

fn parse_zip(bytes: &[u8]) -> Option<Vec<MconEvent>> {
    let ftims = member_text(bytes, "ftims.txt")?;
    let fvals = member_text(bytes, "fvals.txt")?;
    let fadd = member_text(bytes, "fadd.txt")?;
    let rows = parse_raw_rows(&ftims, &fvals, &fadd);
    if rows.is_empty() { None } else { Some(rows) }
}

fn opt_text(v: Option<f32>) -> String {
    match v {
        Some(x) if x.is_finite() => x.to_string(),
        _ => String::new(),
    }
}

pub fn write_events_table(events: &[MconEvent]) -> String {
    let mut out = String::from(
        "jd_utc\tsml_nt\tamplitude_nt\tbay_decrease_nt\tbay_duration_min\tbay_width_min\n",
    );
    for e in events {
        let sml = if e.present & PRES_SML != 0 {
            Some(e.sml)
        } else {
            None
        };
        let amp = if e.present & PRES_AMPLITUDE != 0 {
            Some(e.amplitude)
        } else {
            None
        };
        let dec = if e.present & PRES_BAY_DECREASE != 0 {
            Some(e.bay_decrease)
        } else {
            None
        };
        let dur = if e.present & PRES_BAY_DURATION != 0 {
            Some(e.bay_duration)
        } else {
            None
        };
        let wid = if e.present & PRES_BAY_WIDTH != 0 {
            Some(e.bay_width)
        } else {
            None
        };
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            e.jd_utc,
            opt_text(sml),
            opt_text(amp),
            opt_text(dec),
            opt_text(dur),
            opt_text(wid)
        ));
    }
    out
}

fn parse_float_cell(cell: &str) -> Option<f32> {
    let t = cell.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
}

fn parse_table(text: &str) -> Option<Vec<MconEvent>> {
    let mut out = Vec::new();
    let mut header_seen = false;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = if line.contains('\t') {
            line.split('\t').collect()
        } else if line.contains(',') {
            line.split(',').collect()
        } else {
            line.split_whitespace().collect()
        };
        if !header_seen {
            header_seen = true;
            if cells
                .first()
                .is_some_and(|c| c.trim().eq_ignore_ascii_case("jd_utc"))
            {
                continue;
            }
            return None;
        }
        if cells.len() < 6 {
            continue;
        }
        let jd = match cells[0].trim().parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => v,
            _ => continue,
        };
        let mut present = PRES_TIME;
        let mut sml = 0.0f32;
        let mut amplitude = 0.0f32;
        let mut bay_decrease = 0.0f32;
        let mut bay_duration = 0.0f32;
        let mut bay_width = 0.0f32;
        if let Some(v) = parse_float_cell(cells[1]) {
            sml = v;
            present |= PRES_SML;
        }
        if let Some(v) = parse_float_cell(cells[2]) {
            amplitude = v;
            present |= PRES_AMPLITUDE;
        }
        if let Some(v) = parse_float_cell(cells[3]) {
            bay_decrease = v;
            present |= PRES_BAY_DECREASE;
        }
        if let Some(v) = parse_float_cell(cells[4]) {
            bay_duration = v;
            present |= PRES_BAY_DURATION;
        }
        if let Some(v) = parse_float_cell(cells[5]) {
            bay_width = v;
            present |= PRES_BAY_WIDTH;
        }
        if present == PRES_TIME {
            continue;
        }
        out.push(MconEvent {
            present,
            jd_utc: jd,
            sml,
            amplitude,
            bay_decrease,
            bay_duration,
            bay_width,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_events(bytes: &[u8]) -> Option<Vec<MconEvent>> {
    if bytes.starts_with(b"PK") {
        return parse_zip(bytes);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return parse_table(text);
    }
    None
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let events = parse_events(bytes)?;
    let mut out = Vec::with_capacity(events.len() * 5);
    for e in events {
        let unix = unix_from_jd(e.jd_utc)?;
        for (pres, v, comp) in [
            (PRES_SML, e.sml, COMP_SML),
            (PRES_AMPLITUDE, e.amplitude, COMP_AMPLITUDE),
            (PRES_BAY_DECREASE, e.bay_decrease, COMP_BAY_DECREASE),
            (PRES_BAY_DURATION, e.bay_duration, COMP_BAY_DURATION),
            (PRES_BAY_WIDTH, e.bay_width, COMP_BAY_WIDTH),
        ] {
            if e.present & pres != 0 {
                out.push((unix, v as f64, comp));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MconEvent {
        MconEvent {
            present: PRES_ALL,
            jd_utc: 2439314.5,
            sml: -178.0,
            amplitude: 163.0,
            bay_decrease: 134.0,
            bay_duration: 12.0,
            bay_width: 36.0,
        }
    }

    #[test]
    fn table_roundtrip_keeps_every_component() {
        let table = write_events_table(&[sample()]);
        let parsed = parse_events(table.as_bytes()).expect("table parses");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].present, PRES_ALL);
        assert!((parsed[0].jd_utc - 2439314.5).abs() < 1e-9);
        assert_eq!(parsed[0].sml, -178.0);
        assert_eq!(parsed[0].bay_width, 36.0);
    }

    #[test]
    fn absent_components_are_not_emitted() {
        let r = MconEvent {
            present: PRES_TIME | PRES_SML,
            ..sample()
        };
        let table = write_events_table(&[r]);
        let series = parse_series(table.as_bytes()).expect("series parses");
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].2, COMP_SML);
    }

    #[test]
    fn raw_zip_extracts_ftims_onsets() {
        let ftims = "1970 01 01 00 00 00\n";
        let fvals = "0 0 0 0 0 0 0 0 0 -120\n";
        let fadd = "0 0 0 0 0 0 10 2 4 8\n";
        let rows = parse_raw_rows(ftims, fvals, fadd);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].present, PRES_ALL);
        assert_eq!(rows[0].sml, -120.0);
        assert_eq!(rows[0].amplitude, 10.0);
        assert_eq!(rows[0].bay_decrease, 2.0);
        assert_eq!(rows[0].bay_duration, 4.0);
        assert_eq!(rows[0].bay_width, 8.0);
    }
}
