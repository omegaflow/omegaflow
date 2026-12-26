use crate::archivar::text_table;
use crate::archivar::{Aperture, FieldConfig};

const CATALOG_EPOCH_ISO: &str = "2008-08-04T15:43:36";

const COLUMNS: &[(u32, &str, &str)] = &[
    (0, "ra", "deg"),
    (1, "dec", "deg"),
    (2, "glon", "deg"),
    (3, "glat", "deg"),
    (4, "signif_avg", "1"),
    (5, "flux1000", "ph/s/cm2"),
    (6, "unc_flux1000", "ph/s/cm2"),
    (7, "energy_flux100", "erg/cm2/s"),
    (8, "unc_energy_flux100", "erg/cm2/s"),
    (9, "pl_index", "1"),
    (10, "unc_pl_index", "1"),
    (11, "pivot_energy", "MeV"),
    (12, "lp_index", "1"),
    (13, "lp_beta", "1"),
    (14, "variability_index", "1"),
    (15, "redshift", "1"),
    (16, "nu_syn", "Hz"),
    (17, "nufnu_syn", "erg/cm2/s"),
    (18, "highest_energy", "GeV"),
];

#[derive(Clone, PartialEq, Debug)]
pub struct Table {
    pub names: Vec<String>,
    pub rows: Vec<Vec<Option<f64>>>,
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COLUMNS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

fn component_of(name: &str) -> Option<u32> {
    COLUMNS.iter().find(|c| c.1 == name).map(|c| c.0)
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
            aperture: Aperture::None,
        });
    }
    out
}

pub fn write_tsv(table: &Table) -> Option<String> {
    text_table::write_table(&table.names, &table.rows)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Table> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (names, rows) = text_table::parse_table(text)?;
    Some(Table { names, rows })
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let table = parse_tsv(bytes)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let tdb = crate::archivar::parse_iso_tdb(CATALOG_EPOCH_ISO, &lsk)?;
    let comps: Vec<Option<u32>> = table.names.iter().map(|n| component_of(n)).collect();
    let mut out = Vec::new();
    for row in &table.rows {
        for (j, comp) in comps.iter().enumerate() {
            let Some(comp) = comp else {
                continue;
            };
            let Some(v) = row.get(j).copied().flatten() else {
                continue;
            };
            out.push((tdb, v, *comp));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        Table {
            names: vec![
                "ra".to_string(),
                "dec".to_string(),
                "flux1000".to_string(),
                "pl_index".to_string(),
            ],
            rows: vec![
                vec![Some(10.0), Some(-5.0), Some(2.5e-8), Some(2.1)],
                vec![Some(20.0), None, Some(3.5e-8), Some(1.9)],
            ],
        }
    }

    #[test]
    fn roundtrip_preserves_absence() {
        let t = table();
        let text = write_tsv(&t).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(t));
    }

    #[test]
    fn parse_tsv_rejects_foreign_text_and_truncation() {
        assert!(parse_tsv(b"").is_none());
        assert!(parse_tsv(b"XXXX").is_none());
        let good = write_tsv(&table()).unwrap();
        assert!(parse_tsv(&good.as_bytes()[..good.len() - 1]).is_none());
    }

    #[test]
    fn parse_tsv_rejects_ragged_rows_and_non_finite_values() {
        assert!(parse_tsv(b"ra\tdec\n1\n").is_none());
        assert!(parse_tsv(b"ra\tdec\n1\tNaN\n").is_none());
        assert!(parse_tsv(b"ra\tdec\n1\tinf\n").is_none());
        let nan = Table {
            names: vec!["ra".to_string()],
            rows: vec![vec![Some(f64::NAN)]],
        };
        assert!(write_tsv(&nan).is_none());
    }

    #[test]
    fn series_folds_each_present_column_onto_the_catalog_epoch() {
        let bytes = write_tsv(&table()).unwrap();
        let series = parse_series(bytes.as_bytes()).expect("the encoded asset reads back");
        assert_eq!(series.len(), 7);
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let tdb = crate::archivar::parse_iso_tdb(CATALOG_EPOCH_ISO, &lsk).unwrap();
        assert_eq!(series[0], (tdb, 10.0, component_of("ra").unwrap()));
        assert_eq!(series[2], (tdb, 2.5e-8, component_of("flux1000").unwrap()));
        assert_eq!(series[3], (tdb, 2.1, component_of("pl_index").unwrap()));
        assert_eq!(series[4], (tdb, 20.0, component_of("ra").unwrap()));
    }

    #[test]
    fn an_unknown_column_stays_absent_and_an_empty_frame_is_void() {
        let foreign = Table {
            names: vec!["other".to_string()],
            rows: vec![vec![Some(1.0)]],
        };
        assert!(parse_series(write_tsv(&foreign).unwrap().as_bytes()).is_none());
        let held = Table {
            names: vec!["ra".to_string()],
            rows: vec![vec![None]],
        };
        assert!(parse_series(write_tsv(&held).unwrap().as_bytes()).is_none());
    }

    #[test]
    fn declared_fields_carry_the_read_site_names_and_units() {
        let fields = declared_fields(33554432.0);
        assert_eq!(fields.len(), COLUMNS.len());
        assert_eq!(fields[0].name, "ra");
        assert_eq!(fields[0].unit, "deg");
        assert_eq!(fields[5].name, "flux1000");
        assert_eq!(fields[5].unit, "ph/s/cm2");
        assert_eq!(fields[11].name, "pivot_energy");
        assert_eq!(fields[11].unit, "MeV");
        assert_eq!(component_name(18), Some("highest_energy"));
        assert_eq!(component_name(19), None);
    }
}
