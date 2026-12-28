use crate::archivar::{Aperture, FieldConfig};

pub const HEADER: &str = "t_unix\tpower_north_gw\tpower_south_gw";

pub const COMP_POWER_NORTH: u32 = 0;
pub const COMP_POWER_SOUTH: u32 = 1;

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_POWER_NORTH, "ssusi_hemisphere_power_north", "GW"),
    (COMP_POWER_SOUTH, "ssusi_hemisphere_power_south", "GW"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct SsusiAuroraRecord {
    pub t_unix: f64,
    pub power_north_gw: f64,
    pub power_south_gw: f64,
}

impl SsusiAuroraRecord {
    fn values(&self) -> [(u32, f64); 2] {
        [
            (COMP_POWER_NORTH, self.power_north_gw),
            (COMP_POWER_SOUTH, self.power_south_gw),
        ]
    }
}

pub fn write_tsv(records: &[SsusiAuroraRecord]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in records {
        if !r.t_unix.is_finite() || !r.power_north_gw.is_finite() || !r.power_south_gw.is_finite() {
            return None;
        }
        out.push_str(&format!(
            "{}\t{}\t{}\n",
            r.t_unix, r.power_north_gw, r.power_south_gw
        ));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<SsusiAuroraRecord>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 3 {
            return None;
        }
        let t_unix = cols[0].trim().parse::<f64>().ok()?;
        let power_north_gw = cols[1].trim().parse::<f64>().ok()?;
        let power_south_gw = cols[2].trim().parse::<f64>().ok()?;
        if !t_unix.is_finite() || !power_north_gw.is_finite() || !power_south_gw.is_finite() {
            return None;
        }
        out.push(SsusiAuroraRecord {
            t_unix,
            power_north_gw,
            power_south_gw,
        });
    }
    Some(out)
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
    let records = parse_tsv(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len() * 2);
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        for (comp, v) in r.values() {
            out.push((t, v, comp));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(t: f64, north: f64, south: f64) -> SsusiAuroraRecord {
        SsusiAuroraRecord {
            t_unix: t,
            power_north_gw: north,
            power_south_gw: south,
        }
    }

    #[test]
    fn roundtrip_holds_for_the_compiler_layout() {
        let records = vec![
            record(1_767_225_600.0, 12.5, 3.25),
            record(1_767_225_660.0, 14.0, 4.0),
        ];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).expect("tsv parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].t_unix, 1_767_225_600.0);
        assert_eq!(parsed[0].power_north_gw, 12.5);
        assert_eq!(parsed[0].power_south_gw, 3.25);
        assert_eq!(parsed[1].power_north_gw, 14.0);
    }

    #[test]
    fn foreign_text_and_short_body_are_void() {
        assert!(parse_tsv(b"XXXX").is_none());
        assert!(parse_tsv(b"SSUI").is_none());
        let good = write_tsv(&[record(0.0, 0.0, 0.0)]).unwrap();
        assert!(parse_tsv(&good.as_bytes()[..good.len() - 2]).is_none());
    }

    #[test]
    fn an_absent_value_is_never_a_fabricated_zero() {
        let bad = format!("{HEADER}\n100\tNaN\t2\n");
        assert!(parse_tsv(bad.as_bytes()).is_none());
        assert!(write_tsv(&[record(100.0, f64::NAN, 2.0)]).is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(
            component_name(COMP_POWER_NORTH),
            Some("ssusi_hemisphere_power_north")
        );
        assert_eq!(
            component_name(COMP_POWER_SOUTH),
            Some("ssusi_hemisphere_power_south")
        );
        assert_eq!(component_name(2), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].unit, "GW");
        assert_eq!(fields[1].name, "ssusi_hemisphere_power_south");
    }

    #[test]
    fn parse_series_yields_both_hemispheres_per_record() {
        let text = write_tsv(&[record(1_767_225_600.0, 12.5, 3.25)]).unwrap();
        let series = parse_series(text.as_bytes()).expect("series parses");
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].1, 12.5);
        assert_eq!(series[0].2, COMP_POWER_NORTH);
        assert_eq!(series[1].1, 3.25);
        assert_eq!(series[1].2, COMP_POWER_SOUTH);
    }
}
