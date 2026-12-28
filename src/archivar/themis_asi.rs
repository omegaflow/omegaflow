use crate::archivar::FieldConfig;
use crate::cdf::{CdfFile, value_present};
use std::collections::HashMap;

pub const UNIT: &str = "relative";

pub struct AsiStation {
    pub code: &'static str,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: Option<f64>,
}

pub const STATIONS: [AsiStation; 24] = [
    AsiStation {
        code: "ATHA",
        lat_deg: 54.714,
        lon_deg: -113.314,
        alt_m: Some(550.22),
    },
    AsiStation {
        code: "CHBG",
        lat_deg: 49.814,
        lon_deg: -74.419,
        alt_m: Some(366.53),
    },
    AsiStation {
        code: "EKAT",
        lat_deg: 64.717,
        lon_deg: -110.6703,
        alt_m: Some(437.63),
    },
    AsiStation {
        code: "FSIM",
        lat_deg: 61.762,
        lon_deg: -121.221,
        alt_m: Some(152.85),
    },
    AsiStation {
        code: "FSMI",
        lat_deg: 59.984,
        lon_deg: -111.842,
        alt_m: Some(176.80),
    },
    AsiStation {
        code: "FYKN",
        lat_deg: 66.560,
        lon_deg: -145.214,
        alt_m: Some(155.33),
    },
    AsiStation {
        code: "GAKO",
        lat_deg: 62.407,
        lon_deg: -145.158,
        alt_m: Some(601.12),
    },
    AsiStation {
        code: "GBAY",
        lat_deg: 53.316,
        lon_deg: -60.460,
        alt_m: Some(41.58),
    },
    AsiStation {
        code: "GILL",
        lat_deg: 56.354,
        lon_deg: -94.656,
        alt_m: Some(90.65),
    },
    AsiStation {
        code: "INUV",
        lat_deg: 68.413,
        lon_deg: -133.770,
        alt_m: Some(8.07),
    },
    AsiStation {
        code: "KAPU",
        lat_deg: 49.392,
        lon_deg: -82.320,
        alt_m: Some(198.38),
    },
    AsiStation {
        code: "KIAN",
        lat_deg: 66.971,
        lon_deg: -160.438,
        alt_m: Some(42.19),
    },
    AsiStation {
        code: "KUUJ",
        lat_deg: 58.155,
        lon_deg: -68.532,
        alt_m: Some(79.22),
    },
    AsiStation {
        code: "MCGR",
        lat_deg: 62.953,
        lon_deg: -155.596,
        alt_m: Some(115.23),
    },
    AsiStation {
        code: "NRSQ",
        lat_deg: 61.162,
        lon_deg: -45.442,
        alt_m: Some(46.27),
    },
    AsiStation {
        code: "PGEO",
        lat_deg: 53.815,
        lon_deg: -122.828,
        alt_m: Some(761.62),
    },
    AsiStation {
        code: "PINA",
        lat_deg: 50.163,
        lon_deg: -96.066,
        alt_m: Some(237.66),
    },
    AsiStation {
        code: "RANK",
        lat_deg: 62.828,
        lon_deg: -92.113,
        alt_m: Some(-26.41),
    },
    AsiStation {
        code: "SNAP",
        lat_deg: 63.580,
        lon_deg: -110.870,
        alt_m: Some(418.93),
    },
    AsiStation {
        code: "SNKQ",
        lat_deg: 56.536,
        lon_deg: -79.231,
        alt_m: Some(-28.75),
    },
    AsiStation {
        code: "TALO",
        lat_deg: 69.541,
        lon_deg: -93.554,
        alt_m: Some(-20.29),
    },
    AsiStation {
        code: "TPAS",
        lat_deg: 53.994,
        lon_deg: -100.941,
        alt_m: Some(236.00),
    },
    AsiStation {
        code: "WHIT",
        lat_deg: 61.010,
        lon_deg: -135.223,
        alt_m: Some(741.0),
    },
    AsiStation {
        code: "YKNF",
        lat_deg: 62.520,
        lon_deg: -114.313,
        alt_m: Some(135.06),
    },
];

pub fn station(code: &str) -> Option<&'static AsiStation> {
    STATIONS.iter().find(|s| s.code.eq_ignore_ascii_case(code))
}

pub fn component_name(comp: u32) -> String {
    format!("themis_asi_px_{comp:04}")
}

pub const TKDG_MAGIC: [u8; 4] = *b"TKDG";
pub const TKDG_HEADER_BYTES: usize = 8;
pub const TKDG_ROW_COUNT: usize = 256;
pub const TKDG_ROW_BYTES: usize = 2;

const FODG_TSV_HEADER: &str = "epoch_tdb_s\tcell\tvalue";

pub fn tkdg_component_name(comp: u32) -> String {
    format!("themis_asi_timed_keogram_row_{comp:04}")
}

pub fn fodg_component_name(comp: u32) -> String {
    format!("themis_asi_fodg_cell_{comp:04}")
}

fn relative_fields(
    names: &[String],
    tau: f64,
    name_of: impl Fn(u32) -> String,
) -> Vec<FieldConfig> {
    names
        .iter()
        .enumerate()
        .map(|(comp, _)| {
            let name = name_of(comp as u32);
            FieldConfig {
                key: name.clone(),
                name,
                band_id: None,
                tau,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: UNIT.to_string(),
                freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
                bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
                fold: None,
                aperture: crate::archivar::Aperture::None,
            }
        })
        .collect()
}

pub fn declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    relative_fields(names, tau, component_name)
}

pub fn tkdg_declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    relative_fields(names, tau, tkdg_component_name)
}

pub fn fodg_declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    relative_fields(names, tau, fodg_component_name)
}

const IMAGE_VAR: &str = "thg_ast_fsim";
const TIME_VAR: &str = "thg_ast_fsim_time";

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let file = CdfFile::parse(bytes).ok()?;
    let image = file.var(IMAGE_VAR)?;
    let time_var = file.var(TIME_VAR)?;
    let pixels = file.num_values(image);
    if pixels == 0 {
        return None;
    }
    let times: HashMap<u32, f64> = file
        .var_records(bytes, time_var)
        .ok()?
        .into_iter()
        .filter_map(|(rec, vals)| vals.first().copied().map(|t| (rec, t)))
        .collect();
    let records = file.var_records(bytes, image).ok()?;
    let mut frames = Vec::with_capacity(records.len());
    for (rec, values) in records {
        let (Some(&epoch), true) = (times.get(&rec), values.len() == pixels) else {
            continue;
        };
        if !value_present(epoch) || !values.iter().all(|v| value_present(*v)) {
            continue;
        }
        let mut frame = Vec::with_capacity(pixels);
        let mut fits = true;
        for v in &values {
            let rounded = v.round();
            if *v != rounded || !(0.0..=65535.0).contains(&rounded) {
                fits = false;
                break;
            }
            frame.push(rounded as u16);
        }
        if !fits {
            continue;
        }
        frames.push((epoch, frame));
    }
    frames.sort_by(|a, b| a.0.total_cmp(&b.0));
    if frames.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(frames.len() * pixels);
    for (epoch, values) in frames {
        for (j, value) in values.into_iter().enumerate() {
            out.push((epoch, value as f64, j as u32));
        }
    }
    Some(out)
}

pub fn parse_text(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.ends_with('\n') {
        return None;
    }
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() < 3 {
            continue;
        }
        let Ok(epoch) = cells[0].trim().parse::<f64>() else {
            continue;
        };
        if !epoch.is_finite() {
            return None;
        }
        if cells.len() == 3 {
            let (Ok(row), Ok(value)) = (
                cells[1].trim().parse::<u32>(),
                cells[2].trim().parse::<f64>(),
            ) else {
                continue;
            };
            if !value.is_finite() {
                return None;
            }
            out.push((epoch, value, row));
        } else {
            for (j, cell) in cells[1..].iter().enumerate() {
                let Ok(value) = cell.trim().parse::<f64>() else {
                    continue;
                };
                if !value.is_finite() {
                    return None;
                }
                out.push((epoch, value, j as u32));
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn write_fodg_tsv(
    az_bins: usize,
    el_bins: usize,
    frames: &[(f64, Vec<f32>)],
) -> Option<String> {
    let cells = az_bins.checked_mul(el_bins)?;
    if cells == 0 || frames.is_empty() {
        return None;
    }
    let mut out = format!("# az_bins {az_bins}\n# el_bins {el_bins}\n{FODG_TSV_HEADER}\n");
    for (epoch, values) in frames {
        if !epoch.is_finite() || values.len() != cells {
            return None;
        }
        for (cell, value) in values.iter().enumerate() {
            out.push_str(&format!("{epoch:.17e}\t{cell}\t"));
            if value.is_finite() {
                out.push_str(&format!("{value:.9e}"));
            }
            out.push('\n');
        }
    }
    Some(out)
}

pub fn parse_fodg_frames(text: &str) -> Option<(usize, usize, Vec<(f64, Vec<f32>)>)> {
    let mut az_bins: Option<usize> = None;
    let mut el_bins: Option<usize> = None;
    let mut rows: Vec<(f64, u32, Option<f32>)> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("# az_bins ") {
            az_bins = rest.trim().parse::<usize>().ok();
            continue;
        }
        if let Some(rest) = line.strip_prefix("# el_bins ") {
            el_bins = rest.trim().parse::<usize>().ok();
            continue;
        }
        if line.starts_with('#') || line.trim() == FODG_TSV_HEADER {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != 3 {
            return None;
        }
        let epoch = cells[0].trim().parse::<f64>().ok()?;
        let cell = cells[1].trim().parse::<u32>().ok()?;
        let value = match cells[2].trim() {
            "" => None,
            raw => match raw.parse::<f32>() {
                Ok(v) if v.is_finite() => Some(v),
                _ => return None,
            },
        };
        if !epoch.is_finite() {
            return None;
        }
        rows.push((epoch, cell, value));
    }
    let az_bins = az_bins?;
    let el_bins = el_bins?;
    let cells = az_bins.checked_mul(el_bins)?;
    if cells == 0 || rows.is_empty() {
        return None;
    }
    let mut frames: Vec<(f64, Vec<f32>)> = Vec::new();
    for (epoch, cell, value) in rows {
        if cell as usize >= cells {
            return None;
        }
        if frames.last().map(|(t, _)| *t) != Some(epoch) {
            frames.push((epoch, vec![f32::NAN; cells]));
        }
        let frame = &mut frames.last_mut()?.1;
        frame[cell as usize] = value.unwrap_or(f32::NAN);
    }
    Some((az_bins, el_bins, frames))
}

pub fn parse_fodg(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (_, _, frames) = parse_fodg_frames(text)?;
    let mut out = Vec::new();
    for (epoch, values) in frames {
        for (cell, value) in values.into_iter().enumerate() {
            if value.is_finite() {
                out.push((epoch, value as f64, cell as u32));
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rejects_foreign_bytes() {
        assert!(parse_series(b"").is_none());
        assert!(parse_series(b"XXXX").is_none());
        assert!(parse_series(b"TASI").is_none());
    }

    #[test]
    fn declared_fields_carry_pixel_names_em_relative_and_no_band() {
        let names: Vec<String> = (0..2).map(component_name).collect();
        let fields = declared_fields(&names, 60.0);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].name, "themis_asi_px_0000");
        assert_eq!(fields[1].name, "themis_asi_px_0001");
        assert_eq!(fields[0].unit, UNIT);
        assert_eq!(fields[0].tau, 60.0);
        assert_eq!(fields[0].freq, crate::archivar::spectral::SPECTRAL_NO_BAND);
        assert_eq!(
            fields[0].bin_width,
            crate::archivar::spectral::SPECTRAL_NO_BAND
        );
        assert_eq!(fields[0].aperture, crate::archivar::Aperture::None);
    }

    #[test]
    fn station_table_carries_measured_ellipsoidal_height_and_refuses_pending() {
        let gill = station("gill").expect("gill is measured");
        assert_eq!(gill.code, "GILL");
        assert_eq!(gill.alt_m, Some(90.65));
        let rank = station("RANK").expect("rank is measured");
        assert_eq!(rank.alt_m, Some(-26.41));
        let ekat = station("EKAT").expect("ekat is measured");
        assert_eq!(ekat.lon_deg, -110.6703);
        assert_eq!(ekat.alt_m, Some(437.63));
        assert_eq!(station("ATHA").and_then(|s| s.alt_m), Some(550.22));
        assert_eq!(station("PGEO").and_then(|s| s.alt_m), Some(761.62));
        assert_eq!(station("MCGR").and_then(|s| s.alt_m), Some(115.23));
        assert_eq!(station("MCGR").map(|s| s.lon_deg), Some(-155.596));
        assert_eq!(station("GAKO").and_then(|s| s.alt_m), Some(601.12));
        assert_eq!(station("FYKN").and_then(|s| s.alt_m), Some(155.33));
        assert_eq!(station("SNKQ").and_then(|s| s.alt_m), Some(-28.75));
        assert_eq!(station("FSMI").and_then(|s| s.alt_m), Some(176.80));
        assert_eq!(station("KUUJ").and_then(|s| s.alt_m), Some(79.22));
        assert_eq!(station("NRSQ").and_then(|s| s.alt_m), Some(46.27));
        assert_eq!(station("SNAP").and_then(|s| s.alt_m), Some(418.93));
        assert_eq!(station("TALO").and_then(|s| s.alt_m), Some(-20.29));
        assert_eq!(station("TPAS").and_then(|s| s.alt_m), Some(236.00));
        assert_eq!(station("whit").and_then(|s| s.alt_m), Some(741.0));
        assert_eq!(station("gbay").and_then(|s| s.alt_m), Some(41.58));
        assert!(station("zzzz").is_none());
    }
}
