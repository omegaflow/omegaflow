use crate::archivar::FieldConfig;
use crate::inflate::{gunzip, tar_members};
use crate::lsk::days_from_civil;

pub const UNIT: &str = "km";

const RST_POINT_WORDS: usize = 21;
const TWO_WAY_DOPPLER: u32 = 8;

pub fn component_name(comp: u32) -> String {
    format!("mariner_rst_dtype_{comp:02}")
}

pub fn declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    names
        .iter()
        .map(|name| {
            let name = name.clone();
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

fn words_of(payload: &[u8]) -> Vec<u64> {
    payload
        .as_chunks::<6>()
        .0
        .iter()
        .map(|c| {
            let mut w = 0u64;
            for &b in c {
                w = (w << 6) | (b & 0x3F) as u64;
            }
            w
        })
        .collect()
}

fn single(w: u64) -> f64 {
    let sign = if (w >> 35) & 1 == 1 { -1.0 } else { 1.0 };
    let exp = ((w >> 27) & 0xFF) as i32;
    let frac = (w & 0x07FF_FFFF) as f64 / (2f64.powi(27));
    sign * frac * 2f64.powi(exp - 128)
}

fn rst_points(data: &[u8]) -> Vec<(f64, f64, u32)> {
    let mut out = Vec::new();
    let epoch = match days_from_civil(1950, 1, 1) {
        Some(d) => d as f64 * 86400.0,
        None => return out,
    };
    let mut off = 0usize;
    while off + 2 <= data.len() {
        let len = u16::from_be_bytes([data[off], data[off + 1]]) as usize;
        let start = off + 2;
        let end = start + len;
        if len == 0 || end > data.len() {
            break;
        }
        let words = words_of(&data[start..end]);
        if words.len() == RST_POINT_WORDS {
            let t = epoch + single(words[2]);
            if (-252_460_800.0..=189_345_600.0).contains(&t) {
                out.push((t, single(words[19]), TWO_WAY_DOPPLER));
            }
        }
        off = end;
    }
    out
}

fn parse_rows(data: &[u8]) -> Vec<(f64, f64, u32)> {
    if data.starts_with(&[0x1f, 0x8b]) {
        let Some(unpacked) = gunzip(data) else {
            return Vec::new();
        };
        return parse_tar_rows(&unpacked);
    }
    if tar_members(data).is_some() {
        return parse_tar_rows(data);
    }
    rst_points(data)
}

fn parse_tar_rows(tar: &[u8]) -> Vec<(f64, f64, u32)> {
    let mut out = Vec::new();
    let Some(members) = tar_members(tar) else {
        return out;
    };
    for m in members {
        if !m.name.ends_with("_F1.DAT") && !m.name.ends_with(".DAT") {
            continue;
        }
        if let Some(bytes) = tar.get(m.start..m.end) {
            out.extend(rst_points(bytes));
        }
    }
    out
}

fn parse_tsv(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = if line.contains('\t') {
            line.split('\t').collect()
        } else if line.contains(',') {
            line.split(',').collect()
        } else {
            line.split_whitespace().collect()
        };
        if cells.len() < 3 {
            return None;
        }
        let t = cells[0].trim().parse::<f64>().ok()?;
        let v = cells[1].trim().parse::<f64>().ok()?;
        let comp = cells[2].trim().parse::<u32>().ok()?;
        if !t.is_finite() || !v.is_finite() {
            return None;
        }
        out.push((t, v, comp));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_raw(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    if let Ok(text) = std::str::from_utf8(bytes)
        && (text.starts_with('#')
            || text
                .lines()
                .next()
                .is_some_and(|l| l.contains('\t') || l.contains(',')))
        && let Some(rows) = parse_tsv(text)
    {
        return Some(rows);
    }
    let rows = parse_rows(bytes);
    if rows.is_empty() { None } else { Some(rows) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_fields_carry_dtype_names_em_and_no_band() {
        let names: Vec<String> = (1..=3).map(component_name).collect();
        let fields = declared_fields(&names, 60.0);
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[0].name, "mariner_rst_dtype_01");
        assert_eq!(fields[0].unit, UNIT);
        assert_eq!(fields[0].freq, crate::archivar::spectral::SPECTRAL_NO_BAND);
    }

    #[test]
    fn raw_tsv_fixture_matches_reference_rows() {
        const REF: &str = include_str!("mariner_fixtures/mariner_rst_first.tsv");
        let parsed = parse_raw(REF.as_bytes()).expect("the reference rows parse as TSV");
        let expected: Vec<(f64, f64, u32)> = REF
            .lines()
            .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
            .map(|line| {
                let cells: Vec<&str> = line.split('\t').collect();
                assert_eq!(cells.len(), 3);
                (
                    cells[0].parse().expect("f64 time"),
                    cells[1].parse().expect("f64 value"),
                    cells[2].parse().expect("u32 dtype"),
                )
            })
            .collect();
        assert_eq!(expected.len(), 6);
        assert_eq!(parsed, expected);
    }

    #[test]
    fn raw_dat_point_decodes_time_value_and_dtype() {
        let hex = "000014000001000000000013133420162f19101e00000000122f300128000f100000000011142c0000000d380000000013163100000500050300003c03000501070301000101070003000501070300000000000000000000000000000000000000000000000000000000000000080319231b1206113122340e2e062d2920";
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
            .collect();
        let mut framed = Vec::new();
        framed.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        framed.extend_from_slice(&bytes);
        let rows = parse_raw(&framed).expect("raw point parses");
        assert_eq!(rows.len(), 1);
        assert!((rows[0].0 - (-26_427_064.0)).abs() < 1.0);
        assert!((rows[0].1 - 51_427.087_891).abs() < 1e-3);
        assert_eq!(rows[0].2, TWO_WAY_DOPPLER);
    }
}
