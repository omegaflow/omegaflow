use crate::archivar::{Aperture, FieldConfig};

pub const HEADER: &str = "lat_deg\tlon_deg\tr_km\tt_unix\tfac_uam2";

pub const COMP_FAC: u32 = 0;

const COLUMNS: &[(u32, &str, &str)] = &[(COMP_FAC, "field_aligned_current_density", "uA/m2")];

#[derive(Clone, Debug, PartialEq)]
pub struct AmpereFacRecord {
    pub t_unix: f64,
    pub lat: f64,
    pub lon: f64,
    pub r_km: f64,
    pub fac_uam2: f64,
}

pub fn write_tsv(records: &[AmpereFacRecord]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in records {
        if !r.lat.is_finite()
            || !r.lon.is_finite()
            || !r.r_km.is_finite()
            || !r.t_unix.is_finite()
            || !r.fac_uam2.is_finite()
        {
            return None;
        }
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            r.lat, r.lon, r.r_km, r.t_unix, r.fac_uam2
        ));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<AmpereFacRecord>> {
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
        if cols.len() != 5 {
            return None;
        }
        let lat = cols[0].trim().parse::<f64>().ok()?;
        let lon = cols[1].trim().parse::<f64>().ok()?;
        let r_km = cols[2].trim().parse::<f64>().ok()?;
        let t_unix = cols[3].trim().parse::<f64>().ok()?;
        let fac_uam2 = cols[4].trim().parse::<f64>().ok()?;
        if !lat.is_finite()
            || !lon.is_finite()
            || !r_km.is_finite()
            || !t_unix.is_finite()
            || !fac_uam2.is_finite()
        {
            return None;
        }
        out.push(AmpereFacRecord {
            t_unix,
            lat,
            lon,
            r_km,
            fac_uam2,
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
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        out.push((t, r.fac_uam2, COMP_FAC));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(lat: f64, lon: f64, r_km: f64, t_unix: f64, fac_uam2: f64) -> AmpereFacRecord {
        AmpereFacRecord {
            t_unix,
            lat,
            lon,
            r_km,
            fac_uam2,
        }
    }

    #[test]
    fn roundtrip_holds_for_the_compiler_layout() {
        let records = vec![
            rec(80.0, 100.0, 6800.0, 1_672_531_200.0, 1.25),
            rec(75.0, 250.0, 6900.0, 1_672_531_320.0, -0.5),
        ];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).expect("tsv parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].lat, 80.0);
        assert_eq!(parsed[0].lon, 100.0);
        assert_eq!(parsed[0].r_km, 6800.0);
        assert_eq!(parsed[0].t_unix, 1_672_531_200.0);
        assert_eq!(parsed[0].fac_uam2, 1.25);
        assert_eq!(parsed[1].fac_uam2, -0.5);
    }

    #[test]
    fn foreign_text_and_short_body_are_void() {
        assert!(parse_tsv(b"XXXX").is_none());
        assert!(parse_tsv(b"AMPF").is_none());
        let good = write_tsv(&[rec(0.0, 0.0, 0.0, 0.0, 0.0)]).unwrap();
        assert!(parse_tsv(&good.as_bytes()[..good.len() - 2]).is_none());
    }

    #[test]
    fn an_absent_value_is_never_a_fabricated_zero() {
        let bad = format!("{HEADER}\n80\t100\t6800\t100\tNaN\n");
        assert!(parse_tsv(bad.as_bytes()).is_none());
        assert!(write_tsv(&[rec(80.0, 100.0, 6800.0, 100.0, f64::NAN)]).is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(
            component_name(COMP_FAC),
            Some("field_aligned_current_density")
        );
        assert_eq!(component_name(1), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "field_aligned_current_density");
        assert_eq!(fields[0].unit, "uA/m2");
    }

    #[test]
    fn parse_series_maps_every_record_to_the_one_component() {
        let text = write_tsv(&[
            rec(80.0, 100.0, 6800.0, 1_672_531_200.0, 1.25),
            rec(75.0, 250.0, 6900.0, 1_672_531_320.0, -0.5),
        ])
        .unwrap();
        let series = parse_series(text.as_bytes()).expect("series parses");
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].2, COMP_FAC);
        assert_eq!(series[0].1, 1.25);
        assert_eq!(series[1].1, -0.5);
        assert!(series.iter().all(|(_, _, c)| *c == COMP_FAC));
    }
}
