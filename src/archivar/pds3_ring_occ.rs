pub const COMP_SIGNAL_RE: u32 = 1;
pub const COMP_SIGNAL_IM: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingOccSample {
    pub radius_km: f64,
    pub signal_re: f64,
    pub signal_im: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RingOccFile {
    pub name: String,
    pub direction: String,
    pub samples: Vec<RingOccSample>,
}

#[derive(Clone, Debug)]
pub struct Column {
    pub name: String,
    pub data_type: String,
    pub start_byte: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug)]
pub struct SeriesMeta {
    pub record_bytes: Option<usize>,
    pub interchange: Option<String>,
    pub columns: Vec<Column>,
    pub param_name: Option<String>,
    pub param_min: Option<f64>,
    pub param_interval: Option<f64>,
    pub direction: Option<String>,
}

fn odl_kv(text: &str) -> Vec<(String, String)> {
    let mut cleaned = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let Some(open) = rest.find("/*") else {
            cleaned.push_str(rest);
            break;
        };
        cleaned.push_str(&rest[..open]);
        let Some(close) = rest[open + 2..].find("*/") else {
            break;
        };
        rest = &rest[open + 2 + close + 2..];
    }
    let mut out = Vec::new();
    for line in cleaned.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim().to_string();
        if value.is_empty() {
            continue;
        }
        out.push((key.trim().to_string(), value));
    }
    out
}

pub fn parse_label(text: &str) -> Option<SeriesMeta> {
    let mut record_bytes: Option<usize> = None;
    let mut interchange: Option<String> = None;
    let mut columns: Vec<Column> = Vec::new();
    let mut column: Option<Column> = None;
    let mut param_name: Option<String> = None;
    let mut param_min: Option<f64> = None;
    let mut param_interval: Option<f64> = None;
    let mut direction: Option<String> = None;
    for (key, value) in odl_kv(text) {
        match key.as_str() {
            "OBJECT" => {
                if value == "COLUMN" {
                    column = Some(Column {
                        name: String::new(),
                        data_type: String::new(),
                        start_byte: 0,
                        bytes: 0,
                    });
                }
            }
            "NAME" => {
                if let Some(c) = column.as_mut() {
                    c.name = value;
                }
            }
            "DATA_TYPE" => {
                if let Some(c) = column.as_mut() {
                    c.data_type = value;
                }
            }
            "START_BYTE" => {
                if let Some(c) = column.as_mut() {
                    c.start_byte = value.parse().ok()?;
                }
            }
            "BYTES" => {
                if let Some(c) = column.as_mut() {
                    c.bytes = value.parse().ok()?;
                }
            }
            "END_OBJECT" => {
                if value == "COLUMN"
                    && let Some(c) = column.take()
                {
                    columns.push(c);
                }
            }
            "RECORD_BYTES" => record_bytes = value.parse().ok(),
            "INTERCHANGE_FORMAT" => interchange = Some(value),
            "SAMPLING_PARAMETER_NAME" => param_name = Some(value),
            "MINIMUM_SAMPLING_PARAMETER" => param_min = value.parse().ok(),
            "SAMPLING_PARAMETER_INTERVAL" => param_interval = value.parse().ok(),
            "RING_OCCULTATION_DIRECTION" => direction = Some(value),
            _ => {}
        }
    }
    Some(SeriesMeta {
        record_bytes,
        interchange,
        columns,
        param_name,
        param_min,
        param_interval,
        direction,
    })
}

pub fn decode_dat(bytes: &[u8], meta: &SeriesMeta) -> Option<(Vec<RingOccSample>, usize)> {
    if meta.interchange.as_deref() != Some("BINARY") || meta.record_bytes != Some(8) {
        return None;
    }
    if meta.columns.len() != 2 {
        return None;
    }
    let mut cols = meta.columns.clone();
    cols.sort_by_key(|c| c.start_byte);
    if cols[0].name != "SIGNAL_RE"
        || cols[1].name != "SIGNAL_IM"
        || cols[0].data_type != "IEEE_REAL"
        || cols[1].data_type != "IEEE_REAL"
        || cols[0].start_byte != 1
        || cols[1].start_byte != 5
        || cols[0].bytes != 4
        || cols[1].bytes != 4
    {
        return None;
    }
    let Some(param_min) = meta.param_min else {
        return None;
    };
    let Some(param_interval) = meta.param_interval else {
        return None;
    };
    if meta.param_name.as_deref() != Some("NOMINAL_RING_RADIUS")
        || !param_min.is_finite()
        || !param_interval.is_finite()
        || !(param_min >= 0.0)
        || !(param_interval > 0.0)
    {
        return None;
    }
    let complete = bytes.len() / 8;
    let mut samples = Vec::with_capacity(complete);
    let mut skipped = 0usize;
    for i in 0..complete {
        let at = i * 8;
        let re = f32::from_be_bytes(bytes[at..at + 4].try_into().ok()?) as f64;
        let im = f32::from_be_bytes(bytes[at + 4..at + 8].try_into().ok()?) as f64;
        if !re.is_finite() || !im.is_finite() {
            skipped += 1;
            continue;
        }
        samples.push(RingOccSample {
            radius_km: param_min + i as f64 * param_interval,
            signal_re: re,
            signal_im: im,
        });
    }
    if samples.is_empty() {
        return None;
    }
    Some((samples, skipped))
}

pub fn parse_raw(dat: &[u8], label: &str, name: &str) -> Option<RingOccFile> {
    let meta = parse_label(label)?;
    let direction = meta.direction.clone()?;
    let (samples, _) = decode_dat(dat, &meta)?;
    Some(RingOccFile {
        name: name.to_string(),
        direction,
        samples,
    })
}

pub fn parse_series_raw(dat: &[u8], label: &str) -> Option<Vec<(f64, f64, u32)>> {
    let file = parse_raw(dat, label, "")?;
    series_of(&file)
}

pub fn parse_series_table(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?.trim();
    if header != "radius_km,signal_re,signal_im" {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let fields = crate::archivar::extract::split_csv_line(line);
        if fields.len() != 3 {
            return None;
        }
        let radius_km = fields[0].trim().parse::<f64>().ok()?;
        let signal_re = fields[1].trim().parse::<f64>().ok()?;
        let signal_im = fields[2].trim().parse::<f64>().ok()?;
        if !radius_km.is_finite() || !signal_re.is_finite() || !signal_im.is_finite() {
            return None;
        }
        out.push((radius_km, signal_re, COMP_SIGNAL_RE));
        out.push((radius_km, signal_im, COMP_SIGNAL_IM));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    parse_series_table(bytes)
}

fn series_of(file: &RingOccFile) -> Option<Vec<(f64, f64, u32)>> {
    let mut out = Vec::with_capacity(file.samples.len() * 2);
    for s in &file.samples {
        out.push((s.radius_km, s.signal_re, COMP_SIGNAL_RE));
        out.push((s.radius_km, s.signal_im, COMP_SIGNAL_IM));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn write_series_table(samples: &[RingOccSample]) -> String {
    let mut out = String::from("radius_km,signal_re,signal_im\n");
    for s in samples {
        out.push_str(&format!(
            "{},{},{}\n",
            s.radius_km, s.signal_re, s.signal_im
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LABEL: &str = "PDS_VERSION_ID = PDS3\n\
        RECORD_BYTES = 8\n\
        INTERCHANGE_FORMAT = BINARY\n\
        SAMPLING_PARAMETER_NAME = NOMINAL_RING_RADIUS\n\
        MINIMUM_SAMPLING_PARAMETER = 70000.0\n\
        SAMPLING_PARAMETER_INTERVAL = 0.2\n\
        RING_OCCULTATION_DIRECTION = EGRESS\n\
        OBJECT = COLUMN\n\
        NAME = SIGNAL_RE\n\
        DATA_TYPE = IEEE_REAL\n\
        START_BYTE = 1\n\
        BYTES = 4\n\
        END_OBJECT = COLUMN\n\
        OBJECT = COLUMN\n\
        NAME = SIGNAL_IM\n\
        DATA_TYPE = IEEE_REAL\n\
        START_BYTE = 5\n\
        BYTES = 4\n\
        END_OBJECT = COLUMN\n";

    fn dat(samples: &[(f32, f32)]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(samples.len() * 8);
        for &(re, im) in samples {
            bytes.extend_from_slice(&re.to_be_bytes());
            bytes.extend_from_slice(&im.to_be_bytes());
        }
        bytes
    }

    #[test]
    fn raw_dat_and_label_decode_exact_sample_values() {
        let bytes = dat(&[(0.5, -0.25), (0.75, -0.125)]);
        let file = parse_raw(&bytes, LABEL, "RS1D1SCI.DAT").expect("raw ring occ parses");
        assert_eq!(file.name, "RS1D1SCI.DAT");
        assert_eq!(file.direction, "EGRESS");
        assert_eq!(file.samples.len(), 2);
        assert_eq!(file.samples[0].radius_km, 70000.0);
        assert_eq!(file.samples[0].signal_re, 0.5);
        assert_eq!(file.samples[0].signal_im, -0.25);
        assert_eq!(file.samples[1].radius_km, 70000.2);
        assert_eq!(file.samples[1].signal_re, 0.75);
        assert_eq!(file.samples[1].signal_im, -0.125);
    }

    #[test]
    fn raw_series_emits_both_components_on_radius_axis() {
        let bytes = dat(&[(0.5, -0.25), (0.75, -0.125)]);
        let series = parse_series_raw(&bytes, LABEL).expect("series parses");
        assert_eq!(series.len(), 4);
        assert_eq!(series[0], (70000.0, 0.5, COMP_SIGNAL_RE));
        assert_eq!(series[1], (70000.0, -0.25, COMP_SIGNAL_IM));
        assert_eq!(series[2], (70000.2, 0.75, COMP_SIGNAL_RE));
        assert_eq!(series[3], (70000.2, -0.125, COMP_SIGNAL_IM));
    }

    #[test]
    fn raw_parser_rejects_void_and_truncated_or_non_finite_samples() {
        assert!(parse_raw(b"", LABEL, "x").is_none());
        assert!(parse_raw(&dat(&[(0.5, -0.25)]), "", "x").is_none());
        let nan_bytes = dat(&[(f32::NAN, -0.25), (0.75, -0.125)]);
        let file = parse_raw(&nan_bytes, LABEL, "x").expect("finite sample remains");
        assert_eq!(file.samples.len(), 1);
        assert_eq!(file.samples[0].signal_re, 0.75);
        assert_eq!(file.samples[0].radius_km, 70000.2);
    }

    #[test]
    fn standard_csv_table_roundtrips_values() {
        let samples = vec![
            RingOccSample {
                radius_km: 70000.0,
                signal_re: 0.5,
                signal_im: -0.25,
            },
            RingOccSample {
                radius_km: 70000.2,
                signal_re: 0.75,
                signal_im: -0.125,
            },
        ];
        let table = write_series_table(&samples);
        let series = parse_series_table(table.as_bytes()).expect("table parses");
        assert_eq!(series.len(), 4);
        assert_eq!(series[0], (70000.0, 0.5, COMP_SIGNAL_RE));
        assert_eq!(series[1], (70000.0, -0.25, COMP_SIGNAL_IM));
        assert_eq!(series[3], (70000.2, -0.125, COMP_SIGNAL_IM));
    }
}
