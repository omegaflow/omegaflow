use crate::archivar::FieldConfig;

pub const COMP_ECHO_POWER: u32 = 0;
pub const TTL_S: f64 = 86400.0;
pub const TAU_S: f64 = 86400.0;
pub const FORCE_EM: f64 = 0.0;
pub const KERNEL_INVERSE_SQUARE: f64 = 0.0;

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_ECHO_POWER => Some("jaxa_gpm_ku_echo_power_w"),
        _ => None,
    }
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    vec![FieldConfig {
        key: "jaxa_gpm_ku_echo_power_w".to_string(),
        name: "jaxa_gpm_ku_echo_power_w".to_string(),
        band_id: None,
        tau,
        tau_src: crate::archivar::types::TauSource::Measured,
        unit: "W".to_string(),
        freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
        bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
        fold: None,
        aperture: crate::archivar::Aperture::None,
    }]
}

pub fn write_table(rows: &[(f64, Option<f64>, u32)]) -> String {
    let mut out = String::from("epoch_tdb\tjaxa_gpm_ku_echo_power_w\n");
    for (epoch, value, comp) in rows {
        if *comp != COMP_ECHO_POWER {
            continue;
        }
        match value {
            Some(v) if v.is_finite() && epoch.is_finite() => {
                out.push_str(&format!("{epoch}\t{v}\n"));
            }
            _ => {
                if epoch.is_finite() {
                    out.push_str(&format!("{epoch}\t\n"));
                }
            }
        }
    }
    out
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    let mut saw_header = false;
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
        if cells.len() < 2 {
            return None;
        }
        if cells[0].trim().eq_ignore_ascii_case("epoch_tdb") {
            saw_header = true;
            continue;
        }
        let epoch = match cells[0].trim().parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => continue,
        };
        let cell = cells[1].trim();
        if cell.is_empty() {
            continue;
        }
        let value = match cell.parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => return None,
        };
        out.push((epoch, value, COMP_ECHO_POWER));
    }
    if out.is_empty() && !saw_header {
        None
    } else {
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_roundtrip_keeps_present_rows_and_omits_absent() {
        let rows = vec![
            (1400.0, Some(1.0e-12), COMP_ECHO_POWER),
            (1400.0, None, COMP_ECHO_POWER),
            (1401.0, Some(2.0e-13), COMP_ECHO_POWER),
        ];
        let table = write_table(&rows);
        let parsed = parse_series(table.as_bytes()).expect("table parses");
        assert_eq!(
            parsed,
            vec![
                (1400.0, 1.0e-12, COMP_ECHO_POWER),
                (1401.0, 2.0e-13, COMP_ECHO_POWER)
            ]
        );
    }

    #[test]
    fn an_absent_table_keeps_no_series_row() {
        let table = write_table(&[(1400.0, None, COMP_ECHO_POWER)]);
        let parsed = parse_series(table.as_bytes()).expect("a valid table parses");
        assert!(parsed.is_empty());
    }

    #[test]
    fn a_foreign_or_truncated_table_is_void() {
        assert!(parse_series(b"XXXX").is_none());
        assert!(
            parse_series(b"epoch_tdb\tjaxa_gpm_ku_echo_power_w\n1400\tnot_a_number\n").is_none()
        );
    }

    #[test]
    fn declared_field_carries_the_read_site_name_and_unit() {
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "jaxa_gpm_ku_echo_power_w");
        assert_eq!(fields[0].unit, "W");
        assert_eq!(
            component_name(COMP_ECHO_POWER),
            Some("jaxa_gpm_ku_echo_power_w")
        );
        assert_eq!(component_name(99), None);
    }
}
