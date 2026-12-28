use crate::archivar::FieldConfig;
use crate::archivar::series_tsv;
use crate::lsk::LeapSeconds;

pub const UNIT: &str = "1/(cm2.s.sr)";

pub const COMP_E1E: u32 = 1;
pub const COMP_E1W: u32 = 2;
pub const COMP_E2E: u32 = 3;
pub const COMP_E2W: u32 = 4;
pub const COMP_E3E: u32 = 5;
pub const COMP_E3W: u32 = 6;

const CHANNELS: [(u32, &str, &str); 6] = [
    (COMP_E1E, "E1E", "goes_sem_e1e_flux"),
    (COMP_E1W, "E1W", "goes_sem_e1w_flux"),
    (COMP_E2E, "E2E", "goes_sem_e2e_flux"),
    (COMP_E2W, "E2W", "goes_sem_e2w_flux"),
    (COMP_E3E, "E3E", "goes_sem_e3e_flux"),
    (COMP_E3W, "E3W", "goes_sem_e3w_flux"),
];

const MISSING: f64 = -99999.0;

pub fn component_name(comp: u32) -> Option<&'static str> {
    CHANNELS.iter().find(|c| c.0 == comp).map(|c| c.2)
}

pub fn declared_fields(tau: f64) -> Vec<FieldConfig> {
    CHANNELS
        .iter()
        .map(|(_, _, name)| FieldConfig {
            key: (*name).to_string(),
            name: (*name).to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: UNIT.to_string(),
            freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: crate::archivar::Aperture::None,
        })
        .collect()
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rows = series_tsv::parse_triples(text)?;
    if rows
        .iter()
        .any(|(_, _, comp)| component_name(*comp).is_none())
    {
        return None;
    }
    Some(rows)
}

pub fn parse_epead_csv(text: &str, lsk: &LeapSeconds) -> Option<Vec<(f64, f64, u32)>> {
    let mut lines = text.lines().skip_while(|line| line.trim() != "data:");
    let _ = lines.next()?;
    let header = lines.find(|line| !line.trim().is_empty())?;
    let columns: Vec<&str> = header.split(',').map(str::trim).collect();
    let time_col = columns.iter().position(|c| *c == "time_tag")?;
    let mut selected = Vec::with_capacity(CHANNELS.len());
    for (comp, detector, _) in CHANNELS {
        let flux_name = format!("{detector}_COR_FLUX");
        let qual_name = format!("{detector}_QUAL_FLAG");
        let flux_col = columns.iter().position(|c| *c == flux_name)?;
        let qual_col = columns.iter().position(|c| *c == qual_name)?;
        selected.push((comp, flux_col, qual_col));
    }
    let mut out = Vec::new();
    let mut saw_row = false;
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        let Some(time) = cells.get(time_col).map(|v| v.trim()) else {
            continue;
        };
        let iso = time.replacen(' ', "T", 1);
        let Some(tdb) = crate::archivar::parse_iso_tdb(&iso, lsk) else {
            continue;
        };
        saw_row = true;
        for (comp, flux_col, qual_col) in &selected {
            let qual = cells
                .get(*qual_col)
                .and_then(|v| v.trim().parse::<i64>().ok());
            if qual != Some(0) {
                continue;
            }
            let Some(value) = cells
                .get(*flux_col)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v != MISSING)
            else {
                continue;
            };
            out.push((tdb, value, *comp));
        }
    }
    if !saw_row {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsk::LeapSeconds;

    const SAMPLE: &str = "\
Metadata Description:
dimensions:
record = UNLIMITED;
data:
time_tag,E1E_NUM_PTS,E1E_QUAL_FLAG,E1E_UNCOR_FLUX,E1E_COR_FLUX,E1W_NUM_PTS,E1W_QUAL_FLAG,E1W_UNCOR_FLUX,E1W_COR_FLUX,E2E_NUM_PTS,E2E_QUAL_FLAG,E2E_UNCOR_FLUX,E2E_COR_FLUX,E2W_NUM_PTS,E2W_QUAL_FLAG,E2W_UNCOR_FLUX,E2W_COR_FLUX,E3E_NUM_PTS,E3E_QUAL_FLAG,E3E_UNCOR_FLUX,E3E_COR_FLUX,E3W_NUM_PTS,E3W_QUAL_FLAG,E3W_UNCOR_FLUX,E3W_COR_FLUX
2013-01-01 00:00:00.000,5,0,5.0E+02,4.9E+02,5,0,4.0E+02,3.9E+02,5,0,1.7E+01,1.0E+01,5,0,2.1E+01,1.4E+01,5,0,1.4E+01,1.2E+01,5,0,1.3E+01,1.1E+01
2013-01-01 00:05:00.000,5,0,5.1E+02,5.0E+02,5,1,4.0E+02,3.9E+02,5,0,-99999,-99999,5,0,2.2E+01,1.5E+01,5,0,1.5E+01,1.3E+01,5,0,1.4E+01,1.2E+01
";

    fn lsk() -> LeapSeconds {
        LeapSeconds {
            delta_t_a: 32.184,
            deltas: vec![(0.0, -1e12), (35.0, 1341100800.0)],
        }
    }

    #[test]
    fn csv_reads_corrected_flux_and_drops_bad_quality_and_fill() {
        let records = parse_epead_csv(SAMPLE, &lsk()).expect("EPEAD CSV parses");
        assert_eq!(records.len(), 10);
        assert_eq!(records[0].2, COMP_E1E);
        assert!((records[0].1 - 490.0).abs() < 1e-9);
        assert_eq!(records.iter().filter(|(_, _, c)| *c == COMP_E1W).count(), 1);
        assert_eq!(records.iter().filter(|(_, _, c)| *c == COMP_E2E).count(), 1);
        assert_eq!(records.iter().filter(|(_, _, c)| *c == COMP_E3W).count(), 2);
    }

    #[test]
    fn tsv_roundtrip_and_foreign_text() {
        let rows = parse_epead_csv(SAMPLE, &lsk()).unwrap();
        let text = series_tsv::write_triples(&rows).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(rows));
        assert!(parse_tsv(b"time_tag,E1E_COR_FLUX\n").is_none());
        let unknown = series_tsv::write_triples(&[(1.0, 2.0, 99)]).unwrap();
        assert!(parse_tsv(unknown.as_bytes()).is_none());
        assert!(parse_epead_csv("data:\ntime_tag,E1E_COR_FLUX\n", &lsk()).is_none());
    }

    #[test]
    fn declared_fields_name_the_six_corrected_channels() {
        let fields = declared_fields(300.0);
        assert_eq!(fields.len(), 6);
        assert_eq!(fields[0].name, "goes_sem_e1e_flux");
        assert_eq!(fields[5].name, "goes_sem_e3w_flux");
        assert_eq!(fields[0].unit, UNIT);
        assert_eq!(fields[0].tau, 300.0);
        assert_eq!(component_name(COMP_E2W), Some("goes_sem_e2w_flux"));
        assert_eq!(component_name(7), None);
    }
}
