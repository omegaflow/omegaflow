use crate::archivar::hdf5::{Endian, Hdf5File, decode_f32, decode_f64};

pub const COMP_EUV304: u32 = 1;
pub const COMP_LYA1216: u32 = 2;

const EPOCH_UNIX: f64 = 946728000.0;
const FILL: f64 = -9999.0;
const VALID_MIN: f64 = 1e-9;

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_LYA1216 => Some("goes_euvs_lya1216"),
        _ => None,
    }
}

fn decode_netcdf(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let file = Hdf5File::parse(bytes).ok()?;
    let time_raw = file.read_dataset("time").ok()?;
    let irr_1216 = file.read_dataset("irr_1216_1nm").ok()?;
    let flag_1216 = file.read_dataset("irr_1216_flag").ok()?;
    let au_factor = file.read_dataset("au_factor").ok()?;
    let n = time_raw.len() / 8;
    if irr_1216.len() != n * 4 || flag_1216.len() != n || au_factor.len() != n * 4 {
        return None;
    }
    let lsk = crate::archivar::embedded_lsk()?;
    let mut out = Vec::new();
    for i in 0..n {
        let t = decode_f64(&time_raw, i * 8, Endian::Le)?;
        if t == FILL || !t.is_finite() {
            continue;
        }
        let t_unix = t + EPOCH_UNIX;
        let au = decode_f32(&au_factor, i * 4, Endian::Le)? as f64;
        if !au.is_finite() || au <= 0.0 {
            continue;
        }
        if flag_1216[i] != 0 {
            continue;
        }
        let v = decode_f32(&irr_1216, i * 4, Endian::Le)? as f64;
        if !v.is_finite() || v == FILL || v < VALID_MIN {
            continue;
        }
        let Some(tdb) = lsk.unix_to_tdb(t_unix) else {
            continue;
        };
        out.push((tdb, v * au, COMP_LYA1216));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_csv(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() < 2 {
            continue;
        }
        let (Ok(t), Ok(v)) = (
            cells[0].trim().parse::<f64>(),
            cells[1].trim().parse::<f64>(),
        ) else {
            continue;
        };
        if !t.is_finite() || !v.is_finite() || v <= 0.0 {
            return None;
        }
        let comp = if cells.len() >= 3 {
            match cells[2].trim().parse::<u32>() {
                Ok(c) => c,
                Err(_) => continue,
            }
        } else {
            COMP_LYA1216
        };
        if comp != COMP_LYA1216 {
            continue;
        }
        out.push((t, v, comp));
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    if bytes.starts_with(&[0x89, b'H', b'D', b'F', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return decode_netcdf(bytes);
    }
    parse_csv(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_csv_keeps_lya1216() {
        let text = "tdb,value,component\n1000,0.00052,2\n2000,0.00033,2\n";
        let parsed = parse_csv(text.as_bytes()).expect("raw CSV parses");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], (1000.0, 0.00052, COMP_LYA1216));
    }

    #[test]
    fn rejects_foreign_or_empty_csv() {
        assert!(parse_series(b"X").is_none());
        assert!(parse_series(b"GEUVabc").is_none());
        assert!(parse_csv(b"tdb,value,component\n").is_none());
    }

    #[test]
    fn component_name_names_the_lyman_alpha_line() {
        assert_eq!(component_name(COMP_LYA1216), Some("goes_euvs_lya1216"));
        assert_eq!(component_name(COMP_EUV304), None);
        assert_eq!(component_name(9), None);
    }

    #[test]
    fn rejects_unknown_component() {
        assert!(parse_csv(b"10,1,0\n").is_none());
        assert!(parse_csv(b"10,1,3\n").is_none());
    }
}
