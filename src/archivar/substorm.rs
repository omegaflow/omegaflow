use crate::archivar::hapi_csv::parse_iso_seconds;
use crate::archivar::{Aperture, FieldConfig};

pub const COMP_MLT: u32 = 0;
pub const COMP_MLAT: u32 = 1;
pub const COMP_GLON: u32 = 2;
pub const COMP_GLAT: u32 = 3;

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_MLT, "substorm_mlt_h", "h"),
    (COMP_MLAT, "substorm_mlat_deg", "deg"),
    (COMP_GLON, "substorm_glon_deg", "deg"),
    (COMP_GLAT, "substorm_glat_deg", "deg"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct SubstormOnset {
    pub t_unix: f64,
    pub mlt: Option<f64>,
    pub mlat: Option<f64>,
    pub glon: Option<f64>,
    pub glat: Option<f64>,
}

impl SubstormOnset {
    fn values(&self) -> [Option<f64>; 4] {
        [self.mlt, self.mlat, self.glon, self.glat]
    }
}

fn parse_num(cell: Option<&&str>) -> Option<f64> {
    let t = cell?.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn parse_csv(text: &str) -> Vec<SubstormOnset> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split(',').map(str::trim).collect();
        if cells.len() < 5 {
            continue;
        }
        let Some(t_unix) = parse_iso_seconds(cells[0]) else {
            continue;
        };
        let rec = SubstormOnset {
            t_unix,
            mlt: parse_num(cells.get(1)),
            mlat: parse_num(cells.get(2)),
            glon: parse_num(cells.get(3)),
            glat: parse_num(cells.get(4)),
        };
        if rec.values().iter().any(|v| v.is_some()) {
            out.push(rec);
        }
    }
    out
}

pub fn write_csv(records: &[SubstormOnset]) -> String {
    let mut out = String::from("t_unix,mlt_h,mlat_deg,glon_deg,glat_deg\n");
    for r in records {
        let day = (r.t_unix.div_euclid(86400.0)).floor() as i64;
        let sec = r.t_unix - day as f64 * 86400.0;
        let Some((y, m, d)) = crate::spectral::civil_from_days(day) else {
            continue;
        };
        let hh = (sec / 3600.0).floor() as i64;
        let mm = ((sec - hh as f64 * 3600.0) / 60.0).floor() as i64;
        let ss = sec - hh as f64 * 3600.0 - mm as f64 * 60.0;
        let cell = |v: Option<f64>| match v {
            Some(x) => format!("{x}"),
            None => String::new(),
        };
        out.push_str(&format!(
            "{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:09.6}Z,{},{},{},{}\n",
            cell(r.mlt),
            cell(r.mlat),
            cell(r.glon),
            cell(r.glat)
        ));
    }
    out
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
    let text = std::str::from_utf8(bytes).ok()?;
    let records = parse_csv(text);
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::new();
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        for (comp, v) in [
            (COMP_MLT, r.mlt),
            (COMP_MLAT, r.mlat),
            (COMP_GLON, r.glon),
            (COMP_GLAT, r.glat),
        ] {
            if let Some(v) = v {
                out.push((t, v, comp));
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSV: &str = "Date_UTC,MLT,MLAT,GLON,GLAT\n\
2015-01-01 07:53:00,20.98,71.50,216.35,70.14\n\
2015-01-01 22:19:00,0.40,68.19,25.79,71.09\n";

    #[test]
    fn csv_rows_carry_the_onset_stamp_and_the_four_angles() {
        let records = parse_csv(CSV);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].mlt, Some(20.98));
        assert_eq!(records[0].mlat, Some(71.50));
        assert_eq!(records[0].glon, Some(216.35));
        assert_eq!(records[0].glat, Some(70.14));
    }

    #[test]
    fn a_short_row_is_skipped_and_an_empty_cell_stays_absent() {
        let text = "2015-01-01 07:53:00,20.98,71.50\n\
2015-01-01 08:00:00,,68.19,25.79,71.09\n";
        let records = parse_csv(text);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].mlt, None);
        assert_eq!(records[0].mlat, Some(68.19));
    }

    #[test]
    fn the_header_row_is_no_onset() {
        assert!(parse_csv("Date_UTC,MLT,MLAT,GLON,GLAT\n").is_empty());
    }

    #[test]
    fn raw_csv_series_keeps_present_and_absent_columns() {
        let rows = parse_series(CSV.as_bytes()).expect("raw CSV parses");
        assert!(rows.iter().any(|r| r.2 == COMP_MLT));
        assert!(rows.iter().any(|r| r.2 == COMP_GLAT));
    }

    #[test]
    fn declared_fields_carry_the_read_site_names_and_units() {
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), COLUMNS.len());
        assert_eq!(fields[0].name, "substorm_mlt_h");
        assert_eq!(fields[0].unit, "h");
        assert_eq!(fields[1].unit, "deg");
        assert_eq!(component_name(COMP_GLAT), Some("substorm_glat_deg"));
        assert_eq!(component_name(9), None);
    }

    #[test]
    fn foreign_or_empty_text_is_void() {
        assert!(parse_series(b"XXXX").is_none());
        assert!(parse_series(b"").is_none());
    }
}
