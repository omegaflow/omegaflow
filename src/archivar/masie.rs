pub const REGIONS: &[&str] = &[
    "masie_ice_extent_northern_hemisphere",
    "masie_ice_extent_beaufort_sea",
    "masie_ice_extent_chukchi_sea",
    "masie_ice_extent_east_siberian_sea",
    "masie_ice_extent_laptev_sea",
    "masie_ice_extent_kara_sea",
    "masie_ice_extent_barents_sea",
    "masie_ice_extent_greenland_sea",
    "masie_ice_extent_baffin_bay_gulf_of_st__lawrence",
    "masie_ice_extent_canadian_archipelago",
    "masie_ice_extent_hudson_bay",
    "masie_ice_extent_central_arctic",
    "masie_ice_extent_bering_sea",
    "masie_ice_extent_baltic_sea",
    "masie_ice_extent_sea_of_okhotsk",
    "masie_ice_extent_yellow_sea",
    "masie_ice_extent_cook_inlet",
];

const KM2_TO_M2: f64 = 1.0e6;

pub fn component_name(comp: u32) -> Option<&'static str> {
    let idx = comp.checked_sub(1)? as usize;
    REGIONS.get(idx).copied()
}

pub struct MasieRow {
    pub epoch_unix: f64,
    pub values: Vec<Option<f64>>,
}

fn parse_yyyyddd(cell: &str) -> Option<(i64, i64)> {
    let t = cell.trim();
    if t.len() != 7 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i64 = t.get(0..4)?.parse().ok()?;
    let yday: i64 = t.get(4..7)?.parse().ok()?;
    if !(1..=366).contains(&yday) {
        return None;
    }
    Some((year, yday))
}

fn day_unix(year: i64, yday: i64) -> Option<f64> {
    let base = super::lsk::days_from_civil(year, 1, 1)?;
    Some(((base + yday - 1) * 86400) as f64)
}

fn parse_cell(cell: &str) -> Option<f64> {
    let t = cell.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn region_name(cell: &str) -> String {
    let c = cell.trim();
    match c.find(')') {
        Some(i) => c[i + 1..].trim().to_string(),
        None => c.to_string(),
    }
}

pub fn parse_csv(text: &str) -> Option<(Vec<String>, Vec<MasieRow>)> {
    let mut names: Option<Vec<String>> = None;
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        if names.is_none() {
            if line.trim_start().starts_with("yyyyddd") {
                let parsed: Vec<String> = line.split(',').skip(1).map(region_name).collect();
                if !parsed.is_empty() {
                    names = Some(parsed);
                }
            }
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() < 2 {
            continue;
        }
        let Some((year, yday)) = parse_yyyyddd(cells[0]) else {
            continue;
        };
        let Some(epoch_unix) = day_unix(year, yday) else {
            continue;
        };
        let values: Vec<Option<f64>> = cells[1..].iter().map(|c| parse_cell(c)).collect();
        if values.iter().any(|v| v.is_some()) {
            rows.push(MasieRow { epoch_unix, values });
        }
    }
    let names = names?;
    if rows.is_empty() {
        return None;
    }
    Some((names, rows))
}

pub fn parse_series(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let (_, rows) = parse_csv(text)?;
    let mut out = Vec::new();
    for row in &rows {
        let Some(epoch_tdb) = lsk.unix_to_tdb(row.epoch_unix) else {
            continue;
        };
        for (region, value) in row.values.iter().enumerate() {
            let Some(v) = value else {
                continue;
            };
            out.push((epoch_tdb, v * KM2_TO_M2, (region + 1) as u32));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROBE: &str = "MASIE NSIDC/NIC Sea Ice Product G02186 - Daily Ice Extent by Region in Square Kilometers\n\
yyyyddd, (0) Northern_Hemisphere, (1) Beaufort_Sea, (2) Chukchi_Sea\n\
 2006001,13034723.95, 1069710.81,  966006.16\n\
 2006002,13034723.95,            ,  966006.16\n\
 2006003,       0.00,     11408.53,    6420.96\n";

    #[test]
    fn raw_csv_reads_the_region_header_and_cells() {
        let (names, rows) = parse_csv(PROBE).expect("the probe parses");
        assert_eq!(
            names,
            vec!["Northern_Hemisphere", "Beaufort_Sea", "Chukchi_Sea"]
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].values[0], Some(13034723.95));
        assert_eq!(rows[1].values[1], None);
        assert_eq!(rows[2].values[0], Some(0.0));
        let series = parse_series(PROBE).expect("series parses");
        assert_eq!(series.len(), 8);
        assert_eq!(series[0].2, 1);
        assert!((series[0].1 - 13034723.95 * 1e6).abs() < 1.0);
    }

    #[test]
    fn component_names_carry_the_region_register() {
        assert_eq!(
            component_name(1),
            Some("masie_ice_extent_northern_hemisphere")
        );
        assert_eq!(component_name(17), Some("masie_ice_extent_cook_inlet"));
        assert_eq!(component_name(0), None);
        assert_eq!(component_name(18), None);
    }

    #[test]
    fn foreign_text_is_void() {
        assert!(parse_csv("XXXX").is_none());
        assert!(parse_series("XXXX").is_none());
    }
}
