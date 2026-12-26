use crate::archivar::text_table;
use crate::archivar::FieldConfig;

pub const HEADER: &str = "source_id\tra_deg\tdec_deg\tg_mag\tparallax_mas\tbp_rp";

pub const COMP_G: u32 = 0;
pub const COMP_PARALLAX: u32 = 1;
pub const COMP_BP_RP: u32 = 2;

const RRL_DECLARED_CATALOG_EPOCH_ISO: &str = "2016-01-01T00:00:00";

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_G, "gaia_rrl_g_mag", "mag"),
    (COMP_PARALLAX, "gaia_rrl_parallax_mas", "mas"),
    (COMP_BP_RP, "gaia_rrl_bp_rp", "mag"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct RrlRecord {
    pub source_id: u64,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub g_mag: Option<f64>,
    pub parallax_mas: Option<f64>,
    pub bp_rp: Option<f64>,
}

fn record_valid(r: &RrlRecord) -> bool {
    r.ra_deg.is_finite()
        && (0.0..360.0).contains(&r.ra_deg)
        && r.dec_deg.is_finite()
        && (-90.0..=90.0).contains(&r.dec_deg)
        && r.g_mag.is_none_or(|v| v.is_finite())
        && r.parallax_mas.is_none_or(|v| v.is_finite())
        && r.bp_rp.is_none_or(|v| v.is_finite())
}

pub fn write_tsv(records: &[RrlRecord]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in records {
        if !record_valid(r) {
            return None;
        }
        out.push_str(&format!(
            "{}\t{}\t{}",
            r.source_id, r.ra_deg, r.dec_deg
        ));
        for v in [r.g_mag, r.parallax_mas, r.bp_rp] {
            match v {
                Some(x) => out.push_str(&format!("\t{x}")),
                None => out.push('\t'),
            }
        }
        out.push('\n');
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<RrlRecord>> {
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
        if cols.len() != 6 {
            return None;
        }
        let source_id = cols[0].trim().parse::<u64>().ok()?;
        let ra_deg = cols[1].trim().parse::<f64>().ok()?;
        let dec_deg = cols[2].trim().parse::<f64>().ok()?;
        let opt = |s: &str| -> Option<Option<f64>> {
            let t = s.trim();
            if t.is_empty() {
                return Some(None);
            }
            let v = t.parse::<f64>().ok()?;
            if !v.is_finite() {
                return None;
            }
            Some(Some(v))
        };
        let record = RrlRecord {
            source_id,
            ra_deg,
            dec_deg,
            g_mag: opt(cols[3])?,
            parallax_mas: opt(cols[4])?,
            bp_rp: opt(cols[5])?,
        };
        if !record_valid(&record) {
            return None;
        }
        out.push(record);
    }
    Some(out)
}

pub fn parse_records(bytes: &[u8]) -> Option<Vec<RrlRecord>> {
    parse_tsv(bytes)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    let mut out = Vec::with_capacity(COLUMNS.len());
    for (comp, name, unit) in COLUMNS {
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

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let records = parse_tsv(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let tdb = crate::archivar::parse_iso_tdb(RRL_DECLARED_CATALOG_EPOCH_ISO, &lsk)?;
    let mut out = Vec::new();
    for r in records {
        if let Some(v) = r.g_mag {
            out.push((tdb, v, COMP_G));
        }
        if let Some(v) = r.parallax_mas {
            out.push((tdb, v, COMP_PARALLAX));
        }
        if let Some(v) = r.bp_rp {
            out.push((tdb, v, COMP_BP_RP));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(source_id: u64, g: Option<f64>, par: Option<f64>, bp: Option<f64>) -> RrlRecord {
        RrlRecord {
            source_id,
            ra_deg: 227.281350641993,
            dec_deg: -49.807940181362135,
            g_mag: g,
            parallax_mas: par,
            bp_rp: bp,
        }
    }

    #[test]
    fn roundtrip_keeps_present_and_absent_columns() {
        let records = vec![
            record(
                5902329227124762112,
                Some(17.71831),
                Some(0.1135535987233241),
                Some(0.9884186),
            ),
            record(6070124184786140032, None, None, Some(1.869997)),
        ];
        let text = write_tsv(&records).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(records));
    }

    #[test]
    fn absent_is_never_a_fabricated_zero() {
        let text = write_tsv(&[record(2, None, None, None)]).unwrap();
        let parsed = parse_tsv(text.as_bytes()).expect("the encoded asset reads back");
        assert_eq!(parsed[0].g_mag, None);
        assert_eq!(parsed[0].parallax_mas, None);
        assert_eq!(parsed[0].bp_rp, None);
        assert_eq!(parse_series(text.as_bytes()), Some(Vec::new()));
    }

    #[test]
    fn series_folds_each_present_field_onto_the_declared_catalog_epoch() {
        let text = write_tsv(&[record(2, Some(17.7), None, Some(0.98))]).unwrap();
        let series = parse_series(text.as_bytes()).expect("the encoded asset reads back");
        assert_eq!(series.len(), 2);
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let tdb = crate::archivar::parse_iso_tdb(RRL_DECLARED_CATALOG_EPOCH_ISO, &lsk).unwrap();
        assert_eq!(series[0], (tdb, 17.7, COMP_G));
        assert_eq!(series[1], (tdb, 0.98, COMP_BP_RP));
    }

    #[test]
    fn a_truncated_or_foreign_asset_is_void() {
        assert!(parse_tsv(b"XXXX").is_none());
        let text = write_tsv(&[record(2, Some(1.0), None, None)]).unwrap();
        assert!(parse_tsv(&text.as_bytes()[..text.len() - 3]).is_none());
    }

    #[test]
    fn declared_fields_carry_the_read_site_names_and_units() {
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), COLUMNS.len());
        assert_eq!(fields[0].name, "gaia_rrl_g_mag");
        assert_eq!(fields[1].unit, "mas");
        assert_eq!(component_name(COMP_G), Some("gaia_rrl_g_mag"));
        assert_eq!(component_name(9), None);
    }
}
