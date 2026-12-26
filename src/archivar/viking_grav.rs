use crate::archivar::FieldConfig;

pub const COMP_LATITUDE: u32 = 0;
pub const COMP_LONGITUDE: u32 = 1;
pub const COMP_ACCELERATION: u32 = 2;
pub const COMP_ALTITUDE: u32 = 3;

const VIKING_GRAV_DECLARED_CATALOG_EPOCH_ISO: &str = "1976-01-01T00:00:00";

const COLUMNS: &[(u32, &str, &str, &str)] = &[
    (COMP_LATITUDE, "LATITUDE", "viking_grav_latitude_deg", "deg"),
    (
        COMP_LONGITUDE,
        "LONGITUDE",
        "viking_grav_longitude_deg",
        "deg",
    ),
    (
        COMP_ACCELERATION,
        "ACCELERATION",
        "viking_grav_acceleration_mm_s2",
        "mm/s2",
    ),
    (COMP_ALTITUDE, "ALTITUDE", "viking_grav_altitude_km", "km"),
];

fn comp_of_column(name: &str) -> Option<u32> {
    COLUMNS
        .iter()
        .find(|c| c.1.eq_ignore_ascii_case(name))
        .map(|c| c.0)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.2)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    let mut out = Vec::with_capacity(COLUMNS.len());
    for (comp, _, name, unit) in COLUMNS {
        if component_name(*comp).is_none() {
            continue;
        }
        out.push(FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: (*unit).to_string(),
            freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: crate::archivar::Aperture::None,
        });
    }
    out
}

pub fn write_tsv(columns: &[String], rows: &[Vec<Option<f64>>]) -> Option<String> {
    if columns.is_empty() || rows.is_empty() {
        return None;
    }
    let mut out = columns.join("\t");
    out.push('\n');
    for row in rows {
        if row.len() != columns.len() {
            return None;
        }
        for (i, v) in row.iter().enumerate() {
            if i > 0 {
                out.push('\t');
            }
            if let Some(x) = v {
                if !x.is_finite() {
                    return None;
                }
                out.push_str(&format!("{x:.17e}"));
            }
        }
        out.push('\n');
    }
    Some(out)
}

pub fn parse_tsv(text: &str) -> Option<Vec<Vec<Option<f64>>>> {
    let mut lines = text.lines();
    let header = lines.next()?;
    let names: Vec<&str> = header.trim_end_matches('\r').split('\t').collect();
    if names.is_empty() || !names.iter().any(|n| comp_of_column(n).is_some()) {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != names.len() {
            return None;
        }
        let mut row = Vec::with_capacity(cells.len());
        for cell in cells {
            let t = cell.trim();
            if t.is_empty() {
                row.push(None);
            } else {
                let v = t.parse::<f64>().ok()?;
                if !v.is_finite() {
                    return None;
                }
                row.push(Some(v));
            }
        }
        out.push(row);
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let mut lines = text.lines();
    let header = lines.next()?;
    let names: Vec<String> = header
        .trim_end_matches('\r')
        .split('\t')
        .map(str::to_string)
        .collect();
    let lsk = crate::archivar::embedded_lsk()?;
    let tdb = crate::archivar::parse_iso_tdb(VIKING_GRAV_DECLARED_CATALOG_EPOCH_ISO, &lsk)?;
    let rows = parse_tsv(text)?;
    let mut out = Vec::new();
    for row in &rows {
        for (ci, name) in names.iter().enumerate() {
            let Some(comp) = comp_of_column(name) else {
                continue;
            };
            if let Some(Some(v)) = row.get(ci) {
                out.push((tdb, *v, comp));
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        let columns = vec![
            "LATITUDE".to_string(),
            "LONGITUDE".to_string(),
            "ACCELERATION".to_string(),
            "ALTITUDE".to_string(),
        ];
        let rows = vec![
            vec![Some(12.5), Some(310.25), Some(-140.5), Some(1500.0)],
            vec![Some(-3.0), Some(-180.0), None, Some(200.0)],
        ];
        write_tsv(&columns, &rows).unwrap()
    }

    #[test]
    fn each_present_cell_folds_onto_the_declared_catalog_epoch() {
        let text = fixture();
        let series = parse_series(&text).expect("the TSV table reads back");
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let tdb =
            crate::archivar::parse_iso_tdb(VIKING_GRAV_DECLARED_CATALOG_EPOCH_ISO, &lsk).unwrap();
        assert_eq!(series.len(), 7);
        assert_eq!(series[0], (tdb, 12.5, COMP_LATITUDE));
        assert_eq!(series[1], (tdb, 310.25, COMP_LONGITUDE));
        assert_eq!(series[2], (tdb, -140.5, COMP_ACCELERATION));
        assert_eq!(series[3], (tdb, 1500.0, COMP_ALTITUDE));
        assert_eq!(series[4], (tdb, -3.0, COMP_LATITUDE));
        assert_eq!(series[5], (tdb, -180.0, COMP_LONGITUDE));
        assert_eq!(series[6], (tdb, 200.0, COMP_ALTITUDE));
    }

    #[test]
    fn an_absent_cell_stays_absent() {
        let text = fixture();
        let series = parse_series(&text).unwrap();
        assert_eq!(
            series
                .iter()
                .filter(|(_, _, c)| *c == COMP_ACCELERATION)
                .count(),
            1
        );
    }

    #[test]
    fn a_foreign_asset_is_void() {
        assert!(parse_series("XXXX").is_none());
        assert!(parse_tsv("P3FW").is_none());
    }

    #[test]
    fn declared_columns_carry_the_read_site_names_and_units() {
        let fields = declared_fields(604800.0);
        assert_eq!(fields.len(), COLUMNS.len());
        assert_eq!(fields[0].name, "viking_grav_latitude_deg");
        assert_eq!(fields[2].unit, "mm/s2");
        assert_eq!(
            component_name(COMP_ACCELERATION),
            Some("viking_grav_acceleration_mm_s2")
        );
        assert_eq!(component_name(9), None);
    }
}
