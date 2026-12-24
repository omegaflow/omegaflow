use crate::archivar::fits::{FitsColumn, FitsHeader, FitsTable};
use crate::archivar::lsk::LeapSeconds;
use crate::lsk::days_from_civil;

pub const MAGIC: [u8; 4] = *b"EVL1";
pub const L2_CADENCE_S: f64 = 10.0;
pub const L2_MAX_ROWS_PER_HOUR: usize = 360;
pub const L2_LINES: [(u32, &str); 11] = [
    (0, "Fe XVIII 94A"),
    (1, "Fe VIII 131A"),
    (3, "Fe IX 171A"),
    (6, "Fe XII 195A"),
    (8, "Fe XIV 211A"),
    (10, "Fe XV 284A"),
    (11, "He II 304A"),
    (12, "Fe XVI 335A"),
    (23, "He I 584A"),
    (36, "C III 977A"),
    (38, "O VI 1032A"),
];

pub const COMP_94: u32 = 0;
pub const COMP_131: u32 = 1;
pub const COMP_171: u32 = 3;
pub const COMP_195: u32 = 6;
pub const COMP_211: u32 = 8;
pub const COMP_284: u32 = 10;
pub const COMP_304: u32 = 11;
pub const COMP_335: u32 = 12;
pub const COMP_584: u32 = 23;
pub const COMP_977: u32 = 36;
pub const COMP_1032: u32 = 38;
pub const COMP_DIODE: u32 = 100;

pub fn line_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_94 => Some("94"),
        COMP_131 => Some("131"),
        COMP_171 => Some("171"),
        COMP_195 => Some("195"),
        COMP_211 => Some("211"),
        COMP_284 => Some("284"),
        COMP_304 => Some("304"),
        COMP_335 => Some("335"),
        COMP_584 => Some("584"),
        COMP_977 => Some("977"),
        COMP_1032 => Some("1032"),
        _ => None,
    }
}

pub fn parse_bin(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    if bytes.len() < 8 || bytes[0..4] != MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if n > (bytes.len() - 8) / 20 {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = 8usize;
    for _ in 0..n {
        let t = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let val = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        off += 8;
        let comp = u32::from_le_bytes(bytes.get(off..off + 4)?.try_into().ok()?);
        off += 4;
        if line_name(comp).is_none() && comp != COMP_DIODE {
            return None;
        }
        out.push((t, val, comp));
    }
    Some(out)
}

fn l2_cell_array_f32(
    table: &FitsTable,
    buf: &[u8],
    row: usize,
    col: &FitsColumn,
    k: usize,
) -> Option<f64> {
    if col.code != 'E' || k >= col.repeat {
        return None;
    }
    let base = table.data_start + row * table.row_bytes + col.tbcol - 1;
    let off = base + k * 4;
    let raw = buf.get(off..off + 4)?;
    let v = f32::from_be_bytes(raw.try_into().ok()?);
    if !v.is_finite() || v <= 0.0 {
        return None;
    }
    Some(v as f64)
}

pub fn parse_l2_10s_fits(bytes: &[u8], lsk: &LeapSeconds) -> Result<Vec<(f64, f64, u32)>, String> {
    let (_, mut off) = FitsHeader::parse(bytes, 0)
        .ok_or_else(|| "the primary FITS header stays unread".to_string())?;
    while off + 80 <= bytes.len() {
        let Some((header, _)) = FitsHeader::parse(bytes, off) else {
            break;
        };
        let Some((table, next)) = FitsTable::parse(bytes, off) else {
            break;
        };
        let Some(irr) = table.column("LINE_IRRADIANCE") else {
            off = next;
            continue;
        };
        if irr.repeat < 71 {
            off = next;
            continue;
        }
        let cadence = header
            .f64("CADENCE")
            .ok_or_else(|| "CADENCE absent in the LinesData header".to_string())?;
        if (cadence - L2_CADENCE_S).abs() > 1e-9 {
            return Err(format!("CADENCE {cadence} is not the 10 s EVE L2 contract"));
        }
        if table.n_rows > L2_MAX_ROWS_PER_HOUR {
            return Err(format!(
                "{} rows exceed the 360 rows per hour contract",
                table.n_rows
            ));
        }
        let doy = table.column("YYYYDOY");
        let sod = table.column("SOD");
        let flags = table.column("FLAGS");
        let dio = table.column("DIODE_IRRADIANCE");
        let mut records = Vec::new();
        for row in 0..table.n_rows {
            if let Some(f) = flags
                && table
                    .cell_f64(bytes, row, f)
                    .map(|v| v != 0.0)
                    .unwrap_or(true)
            {
                continue;
            }
            let Some(yy_doy) = doy.and_then(|c| table.cell_f64(bytes, row, c)) else {
                continue;
            };
            let Some(sod_v) = sod.and_then(|c| table.cell_f64(bytes, row, c)) else {
                continue;
            };
            let yyyydoy = yy_doy as i64;
            let year = yyyydoy / 1000;
            let doy_of_year = yyyydoy % 1000;
            let Some(days) = days_from_civil(year, 1, 1) else {
                continue;
            };
            let unix = (days + doy_of_year - 1) as f64 * 86400.0 + sod_v;
            let Some(tdb) = lsk.unix_to_tdb(unix) else {
                continue;
            };
            for (idx, _) in L2_LINES {
                if let Some(v) = l2_cell_array_f32(&table, bytes, row, irr, idx as usize) {
                    records.push((tdb, v, idx));
                }
            }
            if let Some(dio) = dio
                && let Some(v) = l2_cell_array_f32(&table, bytes, row, dio, 0)
            {
                records.push((tdb, v, COMP_DIODE));
            }
        }
        return Ok(records);
    }
    Err("no table carries LINE_IRRADIANCE with 71 lines".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bin(records: &[(f64, f64, u32)]) -> Vec<u8> {
        let mut buf = Vec::with_capacity(8 + records.len() * 20);
        buf.extend_from_slice(&MAGIC);
        buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
        for (t, val, comp) in records {
            buf.extend_from_slice(&t.to_le_bytes());
            buf.extend_from_slice(&val.to_le_bytes());
            buf.extend_from_slice(&comp.to_le_bytes());
        }
        buf
    }

    #[test]
    fn roundtrip() {
        let records = vec![(10.0, 2.5e-9, COMP_94), (20.0, 3.0e-9, COMP_1032)];
        let bytes = bin(&records);
        let parsed = parse_bin(&bytes).unwrap();
        assert_eq!(parsed, records);
    }

    #[test]
    fn rejects_foreign_bytes() {
        assert!(parse_bin(b"X").is_none());
        assert!(parse_bin(b"EVL1abc").is_none());
    }

    #[test]
    fn rejects_unknown_line() {
        let bytes = bin(&[(10.0, 1.0, 2)]);
        assert!(parse_bin(&bytes).is_none());
    }

    #[test]
    fn carries_the_diode_record_the_compiler_writes() {
        let records = vec![(10.0, 2.5e-9, COMP_94), (10.0, 1.0e-2, COMP_DIODE)];
        let bytes = bin(&records);
        let parsed = parse_bin(&bytes).unwrap();
        assert_eq!(parsed, records);
    }
}
