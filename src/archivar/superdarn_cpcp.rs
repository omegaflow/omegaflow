use crate::archivar::{Aperture, FieldConfig};

pub const HEADER: &str = "t_unix\tpot_drop_kv";

pub const COMP_POT_DROP: u32 = 0;

const COLUMNS: &[(u32, &str, &str)] = &[(COMP_POT_DROP, "superdarn_cpcp_pot_drop", "kV")];

#[derive(Clone, Debug, PartialEq)]
pub struct SuperdarnCpcpRecord {
    pub t_unix: f64,
    pub pot_drop_kv: f64,
}

impl SuperdarnCpcpRecord {
    fn values(&self) -> [(u32, f64); 1] {
        [(COMP_POT_DROP, self.pot_drop_kv)]
    }
}

pub fn write_tsv(records: &[SuperdarnCpcpRecord]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in records {
        if !r.t_unix.is_finite() || !r.pot_drop_kv.is_finite() {
            return None;
        }
        out.push_str(&format!("{}\t{}\n", r.t_unix, r.pot_drop_kv));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<SuperdarnCpcpRecord>> {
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
        if cols.len() != 2 {
            return None;
        }
        let t_unix = cols[0].trim().parse::<f64>().ok()?;
        let pot_drop_kv = cols[1].trim().parse::<f64>().ok()?;
        if !t_unix.is_finite() || !pot_drop_kv.is_finite() {
            return None;
        }
        out.push(SuperdarnCpcpRecord {
            t_unix,
            pot_drop_kv,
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
        for (comp, v) in r.values() {
            out.push((t, v, comp));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(t: f64, pot: f64) -> SuperdarnCpcpRecord {
        SuperdarnCpcpRecord {
            t_unix: t,
            pot_drop_kv: pot,
        }
    }

    #[test]
    fn roundtrip_holds_for_the_compiler_layout() {
        let records = vec![rec(1_767_225_600.0, 42.5), rec(1_767_225_660.0, 38.0)];
        let text = write_tsv(&records).unwrap();
        let parsed = parse_tsv(text.as_bytes()).expect("tsv parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].t_unix, 1_767_225_600.0);
        assert_eq!(parsed[0].pot_drop_kv, 42.5);
        assert_eq!(parsed[1].pot_drop_kv, 38.0);
    }

    #[test]
    fn foreign_text_and_short_body_are_void() {
        assert!(parse_tsv(b"XXXX").is_none());
        assert!(parse_tsv(b"CPCP").is_none());
        let good = write_tsv(&[rec(0.0, 0.0)]).unwrap();
        assert!(parse_tsv(&good.as_bytes()[..good.len() - 2]).is_none());
    }

    #[test]
    fn an_absent_value_is_never_a_fabricated_zero() {
        assert!(parse_tsv(b"t_unix\tpot_drop_kv\n100\tNaN\n").is_none());
        assert!(write_tsv(&[rec(100.0, f64::NAN)]).is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(
            component_name(COMP_POT_DROP),
            Some("superdarn_cpcp_pot_drop")
        );
        assert_eq!(component_name(1), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].unit, "kV");
        assert_eq!(fields[0].name, "superdarn_cpcp_pot_drop");
    }

    #[test]
    fn parse_series_yields_the_potential_drop_per_record() {
        let text = write_tsv(&[rec(1_767_225_600.0, 42.5)]).unwrap();
        let series = parse_series(text.as_bytes()).expect("series parses");
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].1, 42.5);
        assert_eq!(series[0].2, COMP_POT_DROP);
    }
}
