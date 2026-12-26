use crate::archivar::{Aperture, FieldConfig};
use crate::lsk::days_from_civil;

pub const COMP_X: u32 = 0;
pub const COMP_Y: u32 = 1;
pub const COMP_Z: u32 = 2;

const FILL_NT: f64 = 99999.999;
const VALID_FLAG: &str = ".";

const COLUMNS: &[(u32, &str, &str)] = &[
    (COMP_X, "carisma_mag_x_nt", "nT"),
    (COMP_Y, "carisma_mag_y_nt", "nT"),
    (COMP_Z, "carisma_mag_z_nt", "nT"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct CarismaMagRecord {
    pub t_unix: f64,
    pub x_nt: f64,
    pub y_nt: f64,
    pub z_nt: f64,
}

impl CarismaMagRecord {
    fn values(&self) -> [(u32, f64); 3] {
        [
            (COMP_X, self.x_nt),
            (COMP_Y, self.y_nt),
            (COMP_Z, self.z_nt),
        ]
    }
}

fn parse_station_line(line: &str) -> Option<()> {
    let mut it = line.split_whitespace();
    let _code = it.next()?;
    let lat: f64 = it.next()?.parse().ok()?;
    let lon: f64 = it.next()?.parse().ok()?;
    let day = it.next()?;
    let coord = it.next()?;
    let unit = it.next()?;
    if day.len() != 8 || !day.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if coord != "GEODETIC" || unit != "nT" {
        return None;
    }
    if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return None;
    }
    Some(())
}

fn parse_datetime(date: &str, time: &str) -> Option<f64> {
    let mut d = date.split('/');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: i64 = d.next()?.parse().ok()?;
    let da: i64 = d.next()?.parse().ok()?;
    if d.next().is_some() {
        return None;
    }
    let mut t = time.split(':');
    let hh: i64 = t.next()?.parse().ok()?;
    let mm: i64 = t.next()?.parse().ok()?;
    let ss: f64 = t.next()?.parse().ok()?;
    if t.next().is_some() || !(0.0..=60.0).contains(&ss) {
        return None;
    }
    let days = days_from_civil(y, mo, da)?;
    Some(days as f64 * 86400.0 + hh as f64 * 3600.0 + mm as f64 * 60.0 + ss)
}

fn component(token: &str) -> Option<f64> {
    let v: f64 = token.parse().ok()?;
    if v.is_finite() && v != FILL_NT {
        Some(v)
    } else {
        None
    }
}

pub fn parse_text(text: &str) -> Option<Vec<CarismaMagRecord>> {
    let lines: Vec<&str> = text.lines().collect();
    let site_idx = lines.iter().position(|l| l.starts_with("# Site"))?;
    let station_line = lines[site_idx + 1..]
        .iter()
        .find(|l| !l.trim().is_empty())?;
    parse_station_line(station_line)?;
    let date_idx = lines.iter().position(|l| l.starts_with("# Date"))?;
    let mut out = Vec::new();
    for line in &lines[date_idx + 1..] {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() != 6 {
            continue;
        }
        let Some(t_unix) = parse_datetime(cells[0].trim(), cells[1].trim()) else {
            continue;
        };
        if cells[5].trim() != VALID_FLAG {
            continue;
        }
        let (Some(x), Some(y), Some(z)) = (
            component(cells[2].trim()),
            component(cells[3].trim()),
            component(cells[4].trim()),
        ) else {
            continue;
        };
        out.push(CarismaMagRecord {
            t_unix,
            x_nt: x,
            y_nt: y,
            z_nt: z,
        });
    }
    out.sort_by(|a, b| a.t_unix.total_cmp(&b.t_unix));
    if out.is_empty() { None } else { Some(out) }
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
    let records = parse_text(text)?;
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::with_capacity(records.len() * 3);
    for r in records {
        let Some(t) = lsk.unix_to_tdb(r.t_unix) else {
            continue;
        };
        for (comp, v) in r.values() {
            out.push((t, v, comp));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured() -> String {
        let mut s = String::new();
        s.push_str("# Site Lat Long yyyymmdd CoordSys Units no of records\n");
        s.push_str("DAWS  64.048 220.890 20090105 GEODETIC nT  1Hz\n");
        s.push_str("# Date(dd/mm/yyyy),time(hh:mi:ss),X,Y,Z,F=. if the data is valid anything else the data is suspect.\n");
        s.push_str("2009/01/05,00:00:00,11191.027,4689.269,56870.568,.\n");
        s.push_str("2009/01/05,00:00:01,11190.973,4689.264,56870.615,.\n");
        s.push_str("2009/01/05,00:00:02,99999.999,99999.999,99999.999,x\n");
        s
    }

    #[test]
    fn raw_text_parses_present_vectors() {
        let records = parse_text(&measured()).expect("raw text parses");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].x_nt, 11191.027);
        let days = days_from_civil(2009, 1, 5).unwrap();
        assert_eq!(records[0].t_unix, (days * 86400) as f64);
        assert_eq!(records[1].t_unix - records[0].t_unix, 1.0);
    }

    #[test]
    fn rejects_foreign_text() {
        assert!(parse_text("").is_none());
        assert!(parse_text("# Site Lat Long yyyymmdd CoordSys Units no of records\nPCN 77.467 290.767 20150101 GEODETIC nT 1Hz\n").is_none());
    }

    #[test]
    fn component_and_field_carry_the_read_site() {
        assert_eq!(component_name(COMP_X), Some("carisma_mag_x_nt"));
        assert_eq!(component_name(COMP_Y), Some("carisma_mag_y_nt"));
        assert_eq!(component_name(COMP_Z), Some("carisma_mag_z_nt"));
        assert_eq!(component_name(3), None);
        let fields = declared_fields(86400.0);
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[0].unit, "nT");
        assert_eq!(fields[2].name, "carisma_mag_z_nt");
    }

    #[test]
    fn parse_series_yields_three_components_per_vector() {
        let series = parse_series(measured().as_bytes()).expect("series parses");
        assert_eq!(series.len(), 6);
        assert_eq!(series[0].2, COMP_X);
        assert_eq!(series[1].2, COMP_Y);
        assert_eq!(series[2].2, COMP_Z);
    }
}
