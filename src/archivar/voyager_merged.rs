use super::units::ymd_to_days;

pub const MAGIC: &[u8; 4] = b"VYM2";
pub const COMP_B_NT: u32 = 1;
pub const COMP_SPEED_KM_S: u32 = 2;
pub const COMP_DENSITY_N_CC: u32 = 3;
pub const COMP_TEMP_K: u32 = 4;
pub const COMP_B_VECTOR_NT: u32 = 5;
pub const COMP_BR_RTN_NT: u32 = 6;
pub const COMP_BT_RTN_NT: u32 = 7;
pub const COMP_BN_RTN_NT: u32 = 8;
pub const COMP_FLOW_THETA_DEG: u32 = 9;
pub const COMP_FLOW_PHI_DEG: u32 = 10;
pub const COMP_DISTANCE_AU: u32 = 11;
pub const COMP_HGI_LAT_DEG: u32 = 12;
pub const COMP_HGI_LON_DEG: u32 = 13;
pub const COMP_FLUX_1: u32 = 14;
pub const COMP_FLUX_2: u32 = 15;
pub const COMP_FLUX_3: u32 = 16;
pub const COMP_FLUX_4: u32 = 17;
pub const COMP_FLUX_5: u32 = 18;
pub const COMP_FLUX_6: u32 = 19;
pub const COMP_FLUX_7: u32 = 20;
pub const COMP_FLUX_8: u32 = 21;
pub const COMP_FLUX_9: u32 = 22;
pub const COMP_FLUX_10: u32 = 23;
pub const COMP_FLUX_11: u32 = 24;
pub const COMP_FLUX_12: u32 = 25;
pub const COMP_FLUX_13: u32 = 26;
pub const COMP_FLUX_14: u32 = 27;
pub const COMP_FLUX_15: u32 = 28;
pub const COMP_FLUX_16: u32 = 29;
pub const COMP_FLUX_17: u32 = 30;
pub const COMP_FLUX_18: u32 = 31;
pub const COMP_FLUX_19: u32 = 32;
pub const COMP_FLUX_20: u32 = 33;
pub const COMP_FLUX_21: u32 = 34;

fn is_fill(tok: &str) -> bool {
    tok.as_bytes().windows(3).any(|w| w == b"999")
}

pub fn parse_text(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let cols: [(usize, u32); 34] = [
        (16, COMP_FLUX_1),
        (17, COMP_FLUX_2),
        (18, COMP_FLUX_3),
        (19, COMP_FLUX_4),
        (20, COMP_FLUX_5),
        (21, COMP_FLUX_6),
        (22, COMP_FLUX_7),
        (23, COMP_FLUX_8),
        (24, COMP_FLUX_9),
        (25, COMP_FLUX_10),
        (26, COMP_FLUX_11),
        (27, COMP_FLUX_12),
        (28, COMP_FLUX_13),
        (29, COMP_FLUX_14),
        (30, COMP_FLUX_15),
        (31, COMP_FLUX_16),
        (32, COMP_FLUX_17),
        (33, COMP_FLUX_18),
        (34, COMP_FLUX_19),
        (35, COMP_FLUX_20),
        (36, COMP_FLUX_21),
        (3, COMP_DISTANCE_AU),
        (4, COMP_HGI_LAT_DEG),
        (5, COMP_HGI_LON_DEG),
        (6, COMP_B_NT),
        (7, COMP_B_VECTOR_NT),
        (8, COMP_BR_RTN_NT),
        (9, COMP_BT_RTN_NT),
        (10, COMP_BN_RTN_NT),
        (11, COMP_SPEED_KM_S),
        (12, COMP_FLOW_THETA_DEG),
        (13, COMP_FLOW_PHI_DEG),
        (14, COMP_DENSITY_N_CC),
        (15, COMP_TEMP_K),
    ];
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let Some(first) = f.first() else {
            continue;
        };
        if first.starts_with('#') || f.len() < 16 {
            continue;
        }
        let Some(year) = f[0].parse::<i64>().ok() else {
            continue;
        };
        let Some(day) = f[1].parse::<i64>().ok() else {
            continue;
        };
        let Some(hour) = f[2].parse::<i64>().ok() else {
            continue;
        };
        let Some(base) = ymd_to_days(year, 1, 1) else {
            continue;
        };
        let unix = base as f64 * 86400.0 + (day - 1) as f64 * 86400.0 + hour as f64 * 3600.0;
        if !unix.is_finite() {
            continue;
        }
        for (idx, comp) in cols {
            let Some(tok) = f.get(idx) else {
                continue;
            };
            if is_fill(tok) {
                continue;
            }
            let Some(value) = tok.parse::<f64>().ok() else {
                continue;
            };
            if !value.is_finite() {
                continue;
            }
            out.push((unix, value, comp));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn write_series(rows: &[(f64, f64, u32)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + rows.len() * 24);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    for (t, v, c) in rows {
        out.extend_from_slice(&t.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&(*c as f64).to_le_bytes());
    }
    out
}

pub fn parse_series(data: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    if data.len() < 8 || &data[0..4] != MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(data[4..8].try_into().ok()?) as usize;
    if data.len() != 8 + count * 24 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let b = 8 + i * 24;
        let t = f64::from_le_bytes(data.get(b..b + 8)?.try_into().ok()?);
        let v = f64::from_le_bytes(data.get(b + 8..b + 16)?.try_into().ok()?);
        let c = f64::from_le_bytes(data.get(b + 16..b + 24)?.try_into().ok()?);
        if !t.is_finite() || !v.is_finite() {
            return None;
        }
        out.push((t, v, c as u32));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: &[u8] = b"1990   1  0  31.07    2.4  205.9 999.999 999.999 999.999 999.999 999.999  386.5    0.1    0.6  0.00719   11026. 9.999e+05\n";

    #[test]
    fn merged_text_keeps_present_components_only() {
        let rows = parse_text(ROW).expect("row parses");
        assert_eq!(rows.len(), 8, "{rows:?}");
        let comps: Vec<u32> = rows.iter().map(|r| r.2).collect();
        assert!(!comps.contains(&COMP_B_NT));
        assert!(comps.contains(&COMP_SPEED_KM_S));
        assert!(comps.contains(&COMP_DENSITY_N_CC));
        assert!(comps.contains(&COMP_TEMP_K));
        assert!(comps.contains(&COMP_FLOW_THETA_DEG));
        assert!(comps.contains(&COMP_FLOW_PHI_DEG));
        assert!(comps.contains(&COMP_DISTANCE_AU));
        assert!(comps.contains(&COMP_HGI_LAT_DEG));
        assert!(comps.contains(&COMP_HGI_LON_DEG));
        assert!(
            (rows
                .iter()
                .find(|r| r.2 == COMP_SPEED_KM_S)
                .expect("speed")
                .1
                - 386.5)
                .abs()
                < 0.01
        );
    }

    #[test]
    fn series_roundtrip() {
        let rows = vec![(1.0, 2.0, COMP_B_NT), (3.0, 4.0, COMP_SPEED_KM_S)];
        let bin = write_series(&rows);
        assert_eq!(parse_series(&bin).expect("roundtrip"), rows);
        assert!(parse_series(b"XXXX").is_none());
    }
}
