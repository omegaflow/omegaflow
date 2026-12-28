const DATA_TYPES: [u8; 2] = [2, 40];
const CHANNELS: usize = 5;

pub fn component_name(comp: u32) -> String {
    format!("bepicolombo_d{}_{:03}", comp >> 8, comp & 0xff)
}

fn unit_of(dtype: u8) -> Option<&'static str> {
    match dtype {
        2 => Some("Hz"),
        40 => Some("km"),
        _ => None,
    }
}

struct PlasmaRow {
    dtype: u8,
    epoch: f64,
    values: [f64; CHANNELS],
}

fn parse_rows(text: &str) -> Option<Vec<PlasmaRow>> {
    let mut rows: Vec<PlasmaRow> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let Some(dtype) = it.next().and_then(|t| t.parse::<u8>().ok()) else {
            continue;
        };
        if unit_of(dtype).is_none() {
            continue;
        }
        let Some(epoch) = it.next().and_then(|t| t.parse::<f64>().ok()) else {
            continue;
        };
        if !epoch.is_finite() {
            continue;
        }
        let mut values = [0.0f64; CHANNELS];
        let mut complete = true;
        for slot in values.iter_mut() {
            match it.next().and_then(|t| t.parse::<f64>().ok()) {
                Some(v) if v.is_finite() => *slot = v,
                _ => {
                    complete = false;
                    break;
                }
            }
        }
        if !complete || it.next().is_some() {
            continue;
        }
        rows.push(PlasmaRow {
            dtype,
            epoch,
            values,
        });
    }
    if rows.is_empty() { None } else { Some(rows) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rows = parse_rows(text)?;
    let mut out = Vec::new();
    for dtype in DATA_TYPES {
        for channel in 0..CHANNELS {
            let comp = (dtype as u32) << 8 | channel as u32;
            for r in rows.iter().filter(|r| r.dtype == dtype) {
                out.push((r.epoch, r.values[channel], comp));
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured() -> &'static str {
        " 2   668655362.000   0.04883576   0.00000000   0.00809027   0.04156590   0.00000000\n\
         2   668655422.000   0.04346983   0.00000000   0.00719753   0.03699875   0.00000000\n\
         40  668655362.000   0.00100000   0.00000000   0.00020000   0.00080000   0.00000000\n\
         7   668655362.000   0.00000000   0.00000000   0.00000000   0.00000000   0.00000000\n"
    }

    #[test]
    fn raw_text_flattens_series_with_composite_comp() {
        let rows = parse_series(measured().as_bytes()).expect("raw text parses");
        assert_eq!(rows.len(), 15);
        assert!(rows.iter().any(|r| r.2 == (2u32 << 8)));
        assert!(rows.iter().any(|r| r.2 == ((40u32 << 8) | 2)));
        assert!(
            rows.iter()
                .any(|r| r.0 == 668655362.0 && r.1 == 0.04883576 && r.2 == (2u32 << 8))
        );
    }

    #[test]
    fn component_name_decodes_dtype_and_channel() {
        assert_eq!(component_name(2u32 << 8), "bepicolombo_d2_000");
        assert_eq!(component_name((40u32 << 8) | 2), "bepicolombo_d40_002");
    }

    #[test]
    fn parse_rejects_foreign_or_empty_text() {
        assert!(parse_series(b"").is_none());
        assert!(parse_series(b"XXXX").is_none());
        assert!(parse_series(b"7 668655362 0 0 0 0 0\n").is_none());
    }
}
