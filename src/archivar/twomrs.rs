pub struct TwomrsRow {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub cz_km_s: f64,
    pub e_cz_km_s: f64,
}

pub fn record(
    ra: Option<f64>,
    dec: Option<f64>,
    cz: Option<f64>,
    e_cz: Option<f64>,
) -> Option<TwomrsRow> {
    let ra = ra?;
    let dec = dec?;
    let cz = cz?;
    let e_cz = e_cz?;
    if !ra.is_finite() || !dec.is_finite() || !cz.is_finite() || !e_cz.is_finite() {
        return None;
    }
    if !(0.0..360.0).contains(&ra) || !(-90.0..=90.0).contains(&dec) {
        return None;
    }
    if e_cz < 0.0 {
        return None;
    }
    Some(TwomrsRow {
        ra_deg: ra,
        dec_deg: dec,
        cz_km_s: cz,
        e_cz_km_s: e_cz,
    })
}

pub fn parse_tsv(text: &str) -> Option<Vec<TwomrsRow>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("ra_deg\t") {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != 4 {
            return None;
        }
        let row = record(
            Some(cells[0].trim().parse::<f64>().ok()?),
            Some(cells[1].trim().parse::<f64>().ok()?),
            Some(cells[2].trim().parse::<f64>().ok()?),
            Some(cells[3].trim().parse::<f64>().ok()?),
        )?;
        out.push(row);
    }
    if out.is_empty() { None } else { Some(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_record_gates() {
        let ok = record(Some(183.25), Some(-2.5), Some(9372.0), Some(14.0))
            .expect("a plausible galaxy row builds");
        assert_eq!(ok.ra_deg, 183.25);
        assert_eq!(ok.cz_km_s, 9372.0);
        assert!(record(None, Some(-2.5), Some(9372.0), Some(14.0)).is_none());
        assert!(record(Some(183.25), Some(-2.5), None, Some(14.0)).is_none());
        assert!(record(Some(183.25), Some(-2.5), Some(9372.0), None).is_none());
        assert!(record(Some(183.25), Some(-2.5), Some(f64::NAN), Some(14.0)).is_none());
        assert!(record(Some(183.25), Some(-95.0), Some(9372.0), Some(14.0)).is_none());
        assert!(record(Some(360.5), Some(-2.5), Some(9372.0), Some(14.0)).is_none());
        assert!(record(Some(183.25), Some(-2.5), Some(9372.0), Some(-1.0)).is_none());
        let zero_cz = record(Some(183.25), Some(-2.5), Some(0.0), Some(14.0))
            .expect("cz 0 is a real value, never a sentinel");
        assert_eq!(zero_cz.cz_km_s, 0.0);
    }

    #[test]
    fn test_tsv_rows_parse() {
        let text = "ra_deg\tdec_deg\tcz_km_s\te_cz_km_s\n183.25\t-2.5\t9372\t14\n";
        let rows = parse_tsv(text).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].ra_deg, 183.25);
        assert!(parse_tsv("2MRS").is_none());
    }
}
