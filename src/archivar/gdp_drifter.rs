pub const COMP_SST: u32 = 1;

const HEADER: &str = "id\tt_unix\tlon_deg\tlat_deg\tsst_k";

#[derive(Clone, Debug, PartialEq)]
pub struct DrifterRecord {
    pub id: u64,
    pub time: f64,
    pub lon: f64,
    pub lat: f64,
    pub sst: Option<f64>,
}

pub fn write_tsv(records: &[DrifterRecord]) -> Option<String> {
    if records.is_empty() {
        return None;
    }
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in records {
        if !r.time.is_finite()
            || !r.lon.is_finite()
            || !r.lat.is_finite()
            || !(-90.0..=90.0).contains(&r.lat)
            || !(-180.0..=180.0).contains(&r.lon)
        {
            return None;
        }
        let sst = match r.sst {
            Some(v) if v.is_finite() && v > 0.0 => format!("{v:.17e}"),
            Some(_) => return None,
            None => String::new(),
        };
        out.push_str(&format!(
            "{}\t{:.17e}\t{:.17e}\t{:.17e}\t{sst}\n",
            r.id, r.time, r.lon, r.lat
        ));
    }
    Some(out)
}

pub fn parse_tsv(text: &str) -> Option<Vec<DrifterRecord>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line == HEADER {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != 5 {
            return None;
        }
        let Ok(id) = cells[0].trim().parse::<u64>() else {
            return None;
        };
        let Ok(time) = cells[1].trim().parse::<f64>() else {
            return None;
        };
        let Ok(lon) = cells[2].trim().parse::<f64>() else {
            return None;
        };
        let Ok(lat) = cells[3].trim().parse::<f64>() else {
            return None;
        };
        if !time.is_finite()
            || !lon.is_finite()
            || !lat.is_finite()
            || !(-90.0..=90.0).contains(&lat)
            || !(-180.0..=180.0).contains(&lon)
        {
            return None;
        }
        let sst = match cells[4].trim() {
            "" => None,
            raw => match raw.parse::<f64>() {
                Ok(v) if v.is_finite() && v > 0.0 => Some(v),
                _ => return None,
            },
        };
        out.push(DrifterRecord {
            id,
            time,
            lon,
            lat,
            sst,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_SST => Some("gdp_drifter_sst_k"),
        _ => None,
    }
}

pub fn to_geo(records: &[DrifterRecord]) -> Vec<crate::geo::GeoRec> {
    records
        .iter()
        .filter_map(|r| {
            let sst = r.sst?;
            Some(crate::geo::GeoRec {
                t: r.time,
                lat: r.lat,
                lon: r.lon,
                alt: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                val: sst,
                comp: COMP_SST,
                station: 0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> DrifterRecord {
        DrifterRecord {
            id: 12345,
            time: 729_777_632.227_242_1,
            lon: -45.5,
            lat: 30.25,
            sst: Some(300.15),
        }
    }

    #[test]
    fn roundtrip_preserves_sst_absence() {
        let present = record();
        let absent = DrifterRecord {
            sst: None,
            ..record()
        };
        let text = write_tsv(&[present.clone(), absent.clone()]).unwrap();
        let parsed = parse_tsv(&text).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, present.id);
        assert_eq!(parsed[0].lon, present.lon);
        assert_eq!(parsed[0].lat, present.lat);
        assert_eq!(parsed[0].sst, Some(300.15));
        assert!(parsed[1].sst.is_none());
    }

    #[test]
    fn refuses_foreign_and_truncated() {
        assert!(parse_tsv("GDPT").is_none());
        assert!(parse_tsv("XXXX").is_none());
    }

    #[test]
    fn refuses_out_of_range_position() {
        let bad = DrifterRecord {
            lat: 91.0,
            ..record()
        };
        assert!(write_tsv(&[bad]).is_none());
    }

    #[test]
    fn to_geo_skips_absent_sst_and_carries_position() {
        let geo = to_geo(&[
            record(),
            DrifterRecord {
                sst: None,
                ..record()
            },
        ]);
        assert_eq!(geo.len(), 1);
        assert_eq!(geo[0].lat, 30.25);
        assert_eq!(geo[0].lon, -45.5);
        assert!((geo[0].val - 300.15).abs() < 1e-9);
        assert_eq!(geo[0].comp, COMP_SST);
    }

    #[test]
    fn component_name_maps_sst() {
        assert_eq!(component_name(COMP_SST), Some("gdp_drifter_sst_k"));
        assert_eq!(component_name(0), None);
    }
}
