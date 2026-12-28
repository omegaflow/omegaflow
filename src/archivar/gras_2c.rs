use crate::archivar::FieldConfig;

pub const GATE_UNIT: &str = "none";

pub fn gate_name(comp: u32) -> String {
    format!("gras_2c_gate_{comp:04}")
}

pub fn gate_field(comp: u32, tau: f64) -> Option<FieldConfig> {
    let name = gate_name(comp);
    Some(FieldConfig {
        key: name.clone(),
        name,
        band_id: None,
        tau,
        tau_src: crate::archivar::types::TauSource::Measured,
        unit: GATE_UNIT.to_string(),
        freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
        bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
        fold: None,
        aperture: crate::archivar::Aperture::None,
    })
}

pub fn write_table(records: &[(f64, f64, u32)]) -> String {
    let mut out = String::from("epoch\tvalue\tgate\n");
    for (t, v, comp) in records {
        if t.is_finite() && v.is_finite() {
            out.push_str(&format!("{t}\t{v}\t{comp}\n"));
        }
    }
    out
}

pub fn parse_series(data: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(data).ok()?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = if line.contains('\t') {
            line.split('\t').collect()
        } else if line.contains(',') {
            line.split(',').collect()
        } else {
            line.split_whitespace().collect()
        };
        if cells.len() < 3 {
            return None;
        }
        if cells[0].trim() == "epoch" && cells[1].trim() == "value" && cells[2].trim() == "gate" {
            continue;
        }
        let t = match cells[0].trim().parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => return None,
        };
        let v = match cells[1].trim().parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => return None,
        };
        let comp = cells[2].trim().parse::<u32>().ok()?;
        out.push((t, v, comp));
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_roundtrip_carries_time_value_and_channel() {
        let records = vec![(1.5e9, 2.5, 0u32), (1.5e9 + 1.0, -3.5, 1u32)];
        let bytes = write_table(&records);
        let series = parse_series(bytes.as_bytes()).expect("series parses");
        assert_eq!(series, records);
    }

    #[test]
    fn parse_rejects_foreign_truncated_and_non_finite() {
        assert!(parse_series(b"").is_none());
        assert!(parse_series(b"XXXX").is_none());
        assert!(parse_series(b"G2CB").is_none());
        let table = write_table(&[(1.0, 2.0, 0)]);
        assert!(parse_series(&table.as_bytes()[..table.len() - 2]).is_none());
        assert!(parse_series(b"epoch\tvalue\tgate\nNaN\t2.0\t0\n").is_none());
        assert!(parse_series(b"epoch\tvalue\tgate\n1.0\tinf\t0\n").is_none());
    }

    #[test]
    fn gate_field_carries_no_spectral_band_until_a_wire_slot_is_earned() {
        let fc = gate_field(0, 600.0).expect("gate field declares");
        assert_eq!(fc.freq, crate::archivar::spectral::SPECTRAL_NO_BAND);
        assert_eq!(fc.bin_width, crate::archivar::spectral::SPECTRAL_NO_BAND);
    }
}
