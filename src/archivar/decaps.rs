pub const COMP_PARALLAX: u32 = 1;
pub const COMP_MAG_R: u32 = 2;
pub const COMP_MAG_I: u32 = 3;
pub const COMP_MAG_Z: u32 = 4;
pub const COMP_DIST: u32 = 5;
pub const COMP_EXTINCTION: u32 = 6;
pub const COMP_RV: u32 = 7;
pub const COMP_LOGT: u32 = 8;
pub const COMP_MINI: u32 = 9;
pub const COMP_MAG_G: u32 = 10;
pub const COMP_MAX: u32 = 10;

pub const TABLE_HEADER: &str = "ra_deg\tdec_deg\tparallax_arcsec\tmag_r\tmag_i\tmag_z\tdist_pc\textinction_mag\trv_km_s\tlogt_yr\tmini\tmag_g";

#[derive(Clone, Debug, PartialEq)]
pub struct DecapsStar {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub parallax_arcsec: Option<f64>,
    pub mag_r: Option<f64>,
    pub mag_i: Option<f64>,
    pub mag_z: Option<f64>,
    pub dist_pc: Option<f64>,
    pub extinction_mag: Option<f64>,
    pub rv_km_s: Option<f64>,
    pub logt_yr: Option<f64>,
    pub mini: Option<f64>,
    pub mag_g: f64,
}

fn opt_text(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() && x > 0.0 => x.to_string(),
        _ => String::new(),
    }
}

pub fn write_table(stars: &[DecapsStar]) -> Option<String> {
    let mut out = String::with_capacity(TABLE_HEADER.len() + 1 + stars.len() * 96);
    out.push_str(TABLE_HEADER);
    out.push('\n');
    for s in stars {
        if !s.ra_deg.is_finite() || !(0.0..360.0).contains(&s.ra_deg) {
            return None;
        }
        if !s.dec_deg.is_finite() || !(-90.0..=90.0).contains(&s.dec_deg) {
            return None;
        }
        if !s.mag_g.is_finite() || s.mag_g <= 0.0 {
            return None;
        }
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            s.ra_deg,
            s.dec_deg,
            opt_text(s.parallax_arcsec),
            opt_text(s.mag_r),
            opt_text(s.mag_i),
            opt_text(s.mag_z),
            opt_text(s.dist_pc),
            opt_text(s.extinction_mag),
            opt_text(s.rv_km_s),
            opt_text(s.logt_yr),
            opt_text(s.mini),
            s.mag_g
        ));
    }
    Some(out)
}

fn opt_value(cell: &str) -> Option<Option<f64>> {
    let t = cell.trim();
    if t.is_empty() || t == "-" {
        return Some(None);
    }
    let v = t.parse::<f64>().ok()?;
    if !v.is_finite() {
        return None;
    }
    if v > 0.0 { Some(Some(v)) } else { Some(None) }
}

pub fn parse_table(bytes: &[u8]) -> Option<Vec<DecapsStar>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut stars = Vec::new();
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
        if cells.len() < 12 {
            return None;
        }
        let ra_deg = match cells[0].trim().parse::<f64>() {
            Ok(v) => v,
            Err(_) => {
                if stars.is_empty() {
                    continue;
                }
                return None;
            }
        };
        let dec_deg = cells[1].trim().parse::<f64>().ok()?;
        if !ra_deg.is_finite() || !(0.0..360.0).contains(&ra_deg) {
            return None;
        }
        if !dec_deg.is_finite() || !(-90.0..=90.0).contains(&dec_deg) {
            return None;
        }
        let mag_g = cells[11].trim().parse::<f64>().ok()?;
        if !mag_g.is_finite() || mag_g <= 0.0 {
            return None;
        }
        let parallax_arcsec = opt_value(cells[2])?;
        let mag_r = opt_value(cells[3])?;
        let mag_i = opt_value(cells[4])?;
        let mag_z = opt_value(cells[5])?;
        let dist_pc = opt_value(cells[6])?;
        let extinction_mag = opt_value(cells[7])?;
        let rv_km_s = opt_value(cells[8])?;
        let logt_yr = opt_value(cells[9])?;
        let mini = opt_value(cells[10])?;
        stars.push(DecapsStar {
            ra_deg,
            dec_deg,
            parallax_arcsec,
            mag_r,
            mag_i,
            mag_z,
            dist_pc,
            extinction_mag,
            rv_km_s,
            logt_yr,
            mini,
            mag_g,
        });
    }
    if stars.is_empty() { None } else { Some(stars) }
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        COMP_PARALLAX => Some("decaps_dr2_parallax_arcsec"),
        COMP_MAG_R => Some("decaps_dr2_r_mag"),
        COMP_MAG_I => Some("decaps_dr2_i_mag"),
        COMP_MAG_Z => Some("decaps_dr2_z_mag"),
        COMP_DIST => Some("decaps_dr2_dist_pc"),
        COMP_EXTINCTION => Some("decaps_dr2_extinction_mag"),
        COMP_RV => Some("decaps_dr2_rv_km_s"),
        COMP_LOGT => Some("decaps_dr2_logt_yr"),
        COMP_MINI => Some("decaps_dr2_mini"),
        COMP_MAG_G => Some("decaps_dr2_g_mag"),
        _ => None,
    }
}

pub fn component_value(star: &DecapsStar, comp: u32) -> Option<f64> {
    match comp {
        COMP_PARALLAX => star.parallax_arcsec,
        COMP_MAG_R => star.mag_r,
        COMP_MAG_I => star.mag_i,
        COMP_MAG_Z => star.mag_z,
        COMP_DIST => star.dist_pc,
        COMP_EXTINCTION => star.extinction_mag,
        COMP_RV => star.rv_km_s,
        COMP_LOGT => star.logt_yr,
        COMP_MINI => star.mini,
        COMP_MAG_G => Some(star.mag_g),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn star() -> DecapsStar {
        DecapsStar {
            ra_deg: 123.456,
            dec_deg: -12.5,
            parallax_arcsec: Some(0.25),
            mag_r: Some(18.4),
            mag_i: None,
            mag_z: None,
            dist_pc: Some(4000.0),
            extinction_mag: None,
            rv_km_s: None,
            logt_yr: None,
            mini: None,
            mag_g: 19.1,
        }
    }

    #[test]
    fn table_roundtrip_preserves_absence() {
        let table = write_table(&[star()]).unwrap();
        let parsed = parse_table(table.as_bytes()).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].ra_deg, 123.456);
        assert_eq!(parsed[0].dec_deg, -12.5);
        assert_eq!(parsed[0].parallax_arcsec, Some(0.25));
        assert_eq!(parsed[0].mag_i, None);
        assert_eq!(parsed[0].mag_g, 19.1);
    }

    #[test]
    fn refuses_foreign_and_truncated_tables() {
        assert!(parse_table(b"").is_none());
        assert!(parse_table(b"NOPE").is_none());
        let table = write_table(&[star()]).unwrap();
        let broken = table.replacen("\t19.1\n", "\tbad\n", 1);
        assert!(parse_table(broken.as_bytes()).is_none());
    }
}
