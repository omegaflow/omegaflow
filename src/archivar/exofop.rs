#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToiRec {
    pub tic_id: u64,
    pub toi: f64,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub bjd: f64,
    pub depth_ppm: f64,
}

const COL_TIC_ID: usize = 0;
const COL_TOI: usize = 1;
const COL_RA: usize = 25;
const COL_DEC: usize = 26;
const COL_EPOCH_BJD: usize = 31;
const COL_DEPTH_PPM: usize = 39;

fn cell<'a>(cells: &'a [&str], idx: usize) -> Option<&'a str> {
    cells.get(idx).map(|s| s.trim()).filter(|s| !s.is_empty())
}

fn cell_f64(cells: &[&str], idx: usize) -> Option<f64> {
    let v: f64 = cell(cells, idx)?.parse().ok()?;
    v.is_finite().then_some(v)
}

pub fn sexagesimal_deg(s: &str, hours: bool) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (neg, rest) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let mut parts = rest.split(':');
    let d: f64 = parts.next()?.trim().parse().ok()?;
    let m: f64 = parts.next()?.trim().parse().ok()?;
    let sec: f64 = parts.next()?.trim().parse().ok()?;
    let mut deg = d + m / 60.0 + sec / 3600.0;
    if hours {
        deg *= 15.0;
    }
    if neg {
        deg = -deg;
    }
    deg.is_finite().then_some(deg)
}

pub fn parse_row(line: &str) -> Option<ToiRec> {
    let cells: Vec<&str> = line.split('|').collect();
    let tic_id: u64 = cell(&cells, COL_TIC_ID)?.parse().ok()?;
    let toi = cell_f64(&cells, COL_TOI)?;
    if toi <= 0.0 {
        return None;
    }
    let ra_deg = sexagesimal_deg(cell(&cells, COL_RA)?, true)?;
    let dec_deg = sexagesimal_deg(cell(&cells, COL_DEC)?, false)?;
    if !(0.0..360.0).contains(&ra_deg) || dec_deg.abs() > 90.0 {
        return None;
    }
    let bjd = cell_f64(&cells, COL_EPOCH_BJD)?;
    if bjd <= 2_400_000.0 {
        return None;
    }
    let depth_ppm = cell_f64(&cells, COL_DEPTH_PPM)?;
    if depth_ppm <= 0.0 {
        return None;
    }
    Some(ToiRec {
        tic_id,
        toi,
        ra_deg,
        dec_deg,
        bjd,
        depth_ppm,
    })
}

pub fn parse_toi_csv(bytes: &[u8]) -> Option<Vec<ToiRec>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim().is_empty() || !header.contains('|') {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rec) = parse_row(line) {
            out.push(rec);
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: &str = "231663901|101.01||5|5|5|5|5|5|5|86.8|209.9|115.19|63.3|0|1|3|KP|KP|12.4069|0.006||1|spoc-s01-s69-b0A-KP|SPOC|21:14:56.88|-55:52:18.71|12.641|0.044|-16.011|0.041|2458326.009117|0.00013154597|1.43036994965074|0.00000077233494|1.61659940399439|0.019208942|20.784|0.200653|18960.7122943629|184.79134|13.1874503075824|.6576402|1281.2408253875|1525.90480889146|151.72173|375.31|4.411|5600||4.48851||.890774011611938|.0438467|||1.05|.129454|1,27,67|2018-09-05|2024-09-06|2025-07-31 12:59:22|WASP-46 b";

    #[test]
    fn sexagesimal_ra_and_dec_to_degrees() {
        let ra = sexagesimal_deg("21:14:56.88", true).unwrap();
        assert!((ra - 318.737).abs() < 1e-3);
        let dec = sexagesimal_deg("-55:52:18.71", false).unwrap();
        assert!((dec + 55.871864).abs() < 1e-5);
        assert!(sexagesimal_deg("", true).is_none());
        assert!(sexagesimal_deg("21:14", true).is_none());
    }

    #[test]
    fn raw_pipe_row_keeps_measured_values() {
        let rec = parse_row(ROW).unwrap();
        assert_eq!(rec.tic_id, 231663901);
        assert_eq!(rec.toi, 101.01);
        assert!((rec.ra_deg - 318.737).abs() < 1e-3);
        assert!((rec.dec_deg + 55.871864).abs() < 1e-5);
        assert!((rec.bjd - 2_458_326.009117).abs() < 1e-6);
        assert!((rec.depth_ppm - 18960.7122943629).abs() < 1e-6);
    }

    #[test]
    fn raw_pipe_table_skips_void_rows_and_rejects_header_only() {
        let table = format!("TIC ID|TOI|RA|DEC|BJD|Depth\n{ROW}\n");
        assert_eq!(parse_toi_csv(table.as_bytes()).unwrap().len(), 1);
        assert!(parse_toi_csv(b"TIC ID|TOI\n").is_none());
        assert!(parse_toi_csv(b"not a table").is_none());
    }

    #[test]
    fn void_row_on_bjd_or_depth_stays_absent() {
        let cells = ROW.split('|').collect::<Vec<_>>();
        let mut low_bjd = cells.clone();
        low_bjd[COL_EPOCH_BJD] = "2450000.0";
        assert!(parse_row(&low_bjd.join("|")).is_some());
        low_bjd[COL_EPOCH_BJD] = "2399999.0";
        assert!(parse_row(&low_bjd.join("|")).is_none());
        let mut zero_depth = cells;
        zero_depth[COL_DEPTH_PPM] = "0";
        assert!(parse_row(&zero_depth.join("|")).is_none());
    }
}
