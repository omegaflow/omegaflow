use crate::archivar::json::{JsonVal, jstr, parse_json};
use crate::archivar::{Aperture, FieldConfig};
use crate::lsk::days_from_civil;

pub const COMP_FREQ_LOW: u32 = 0;
pub const COMP_FREQ_HIGH: u32 = 1;
pub const COMP_DURATION: u32 = 2;
pub const COMP_TYPE: u32 = 3;
pub const COMP_SUBTYPE: u32 = 4;

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_FREQ_LOW, "swpc_radio_burst_freq_low_mhz", "MHz"),
    (COMP_FREQ_HIGH, "swpc_radio_burst_freq_high_mhz", "MHz"),
    (COMP_DURATION, "swpc_radio_burst_duration_s", "s"),
    (COMP_TYPE, "swpc_radio_burst_type_code", "1"),
    (COMP_SUBTYPE, "swpc_radio_burst_subtype_code", "1"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct BurstRecord {
    pub t_unix: f64,
    pub freq_low_mhz: Option<f64>,
    pub freq_high_mhz: Option<f64>,
    pub duration_s: Option<f64>,
    pub type_code: Option<f64>,
    pub subtype_code: Option<f64>,
}

fn parse_iso_unix(s: &str) -> Option<f64> {
    let (date, time) = s.split_once('T')?;
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let mo: i64 = dp.next()?.parse().ok()?;
    let d: i64 = dp.next()?.parse().ok()?;
    let days = days_from_civil(y, mo, d)?;
    let time = time.trim_end_matches('Z');
    let mut tp = time.split(':');
    let h: i64 = tp.next()?.parse().ok()?;
    let mi: i64 = tp.next()?.parse().ok()?;
    let sec: f64 = tp.next()?.parse().ok()?;
    if !(0.0..60.0).contains(&sec) {
        return None;
    }
    Some((days * 86_400 + h * 3600 + mi * 60) as f64 + sec)
}

fn roman_type(s: &str) -> Option<f64> {
    let head = s.split('/').next()?.trim().to_ascii_uppercase();
    let v = match head.as_str() {
        "I" => 1.0,
        "II" => 2.0,
        "III" => 3.0,
        "IV" => 4.0,
        "V" => 5.0,
        _ => head.parse::<f64>().ok()?,
    };
    Some(v)
}

fn subtype_of(s: &str) -> Option<f64> {
    let (_, tail) = s.split_once('/')?;
    tail.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_frequency(s: &str) -> (Option<f64>, Option<f64>) {
    let s = s.trim();
    if let Some((lo, hi)) = s.split_once('-') {
        let lo = lo.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let hi = hi.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        (lo, hi)
    } else {
        (s.parse::<f64>().ok().filter(|v| v.is_finite()), None)
    }
}

pub fn parse_text(text: &str) -> Vec<BurstRecord> {
    let Some(json) = parse_json(text) else {
        return Vec::new();
    };
    let JsonVal::Arr(events) = json else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for event in &events {
        if jstr(event, "type").as_deref() != Some("RSP") {
            continue;
        }
        let Some(begin) = jstr(event, "begin_datetime") else {
            continue;
        };
        let Some(t_unix) = parse_iso_unix(&begin) else {
            continue;
        };
        let (freq_low_mhz, freq_high_mhz) = match jstr(event, "frequency") {
            Some(s) => parse_frequency(&s),
            None => (None, None),
        };
        let duration_s = match (
            Some(t_unix),
            jstr(event, "end_datetime").and_then(|s| parse_iso_unix(&s)),
        ) {
            (Some(start), Some(end)) if end >= start => Some(end - start),
            _ => None,
        };
        let burst_type = jstr(event, "particulars1");
        let type_code = burst_type.as_deref().and_then(roman_type);
        let subtype_code = burst_type.as_deref().and_then(subtype_of);
        out.push(BurstRecord {
            t_unix,
            freq_low_mhz,
            freq_high_mhz,
            duration_s,
            type_code,
            subtype_code,
        });
    }
    out
}

pub fn parse_raw(bytes: &[u8]) -> Option<Vec<BurstRecord>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let json = parse_json(text)?;
    if !matches!(json, JsonVal::Arr(_)) {
        return None;
    }
    Some(parse_text(text))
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

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_raw(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::new();
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        for (comp, v) in [
            (COMP_FREQ_LOW, r.freq_low_mhz),
            (COMP_FREQ_HIGH, r.freq_high_mhz),
            (COMP_DURATION, r.duration_s),
            (COMP_TYPE, r.type_code),
            (COMP_SUBTYPE, r.subtype_code),
        ] {
            if let Some(v) = v {
                out.push((t, v, comp));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
      {"begin_datetime":"2026-10-10T20:40:24","end_datetime":"2026-10-10T20:40:42","type":"RSP","frequency":"025-074","particulars1":"III/1"},
      {"begin_datetime":"2026-10-10T20:12:48","end_datetime":"2026-10-10T20:13:06","type":"RSP","frequency":"025-180","particulars1":"III/2"},
      {"begin_datetime":"2026-10-10T19:00:00","end_datetime":null,"type":"RBR","frequency":"1415","particulars1":"130"}
    ]"#;

    #[test]
    fn the_sweep_list_reads_time_frequency_type_and_duration() {
        let records = parse_text(SAMPLE);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].freq_low_mhz, Some(25.0));
        assert_eq!(records[0].freq_high_mhz, Some(74.0));
        assert_eq!(records[0].duration_s, Some(18.0));
        assert_eq!(records[0].type_code, Some(3.0));
        assert_eq!(records[0].subtype_code, Some(1.0));
        assert_eq!(records[1].freq_high_mhz, Some(180.0));
        assert_eq!(records[1].subtype_code, Some(2.0));
        assert!((records[0].t_unix - 1_791_664_824.0).abs() < 1e-9);
    }

    #[test]
    fn raw_json_series_keeps_present_and_absent_columns() {
        let rows = parse_series(SAMPLE.as_bytes()).expect("raw JSON parses");
        assert_eq!(rows.len(), 10);
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let t0 = lsk.unix_to_tdb(1_791_664_824.0).unwrap();
        let low = rows
            .iter()
            .find(|r| r.2 == COMP_FREQ_LOW && (r.0 - t0).abs() < 1e-6)
            .expect("first sweep low frequency");
        assert_eq!(low.1, 25.0);
        let high = rows
            .iter()
            .find(|r| r.2 == COMP_FREQ_HIGH && (r.0 - t0).abs() < 1e-6)
            .expect("first sweep high frequency");
        assert_eq!(high.1, 74.0);
        let dur = rows
            .iter()
            .find(|r| r.2 == COMP_DURATION && (r.0 - t0).abs() < 1e-6)
            .expect("first sweep duration");
        assert_eq!(dur.1, 18.0);
        let kind = rows
            .iter()
            .find(|r| r.2 == COMP_TYPE && (r.0 - t0).abs() < 1e-6)
            .expect("first sweep type");
        assert_eq!(kind.1, 3.0);
        assert!(parse_raw(b"not json").is_none());
    }

    #[test]
    fn a_non_sweep_event_is_not_pressed_into_the_sweep_format() {
        let only_rbr =
            r#"[{"begin_datetime":"2026-10-10T19:00:00","type":"RBR","frequency":"1415"}]"#;
        assert!(parse_text(only_rbr).is_empty());
    }
}
