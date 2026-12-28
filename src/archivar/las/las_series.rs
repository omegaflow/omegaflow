use crate::geo::{
    COMP_LAS_CLASSIFICATION, COMP_LAS_INTENSITY, COMP_LAS_X, COMP_LAS_Y, COMP_LAS_Z, MAGIC_LAS,
};

const LEGACY_HEADER_BYTES: usize = 8;
const LEGACY_REC_BYTES: usize = 35;

pub const TSV_HEADER: &str = "t_tdb_s\tx_icrs_m\ty_icrs_m\tz_icrs_m\tintensity_dn\tclassification";

#[derive(Clone, Debug, PartialEq)]
pub struct LasSample {
    pub t_tdb: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub intensity: u16,
    pub classification: u8,
}

pub fn write_tsv(records: &[LasSample]) -> Option<String> {
    let mut out = String::from(TSV_HEADER);
    out.push('\n');
    for r in records {
        let nums = [r.t_tdb, r.x, r.y, r.z];
        if nums.iter().any(|v| !v.is_finite()) {
            return None;
        }
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            r.t_tdb, r.x, r.y, r.z, r.intensity, r.classification
        ));
    }
    Some(out)
}

pub fn parse_tsv_samples(text: &str) -> Option<Vec<LasSample>> {
    if !text.ends_with('\n') {
        return None;
    }
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != TSV_HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 6 {
            return None;
        }
        let t_tdb = cols[0].trim().parse::<f64>().ok()?;
        let x = cols[1].trim().parse::<f64>().ok()?;
        let y = cols[2].trim().parse::<f64>().ok()?;
        let z = cols[3].trim().parse::<f64>().ok()?;
        if !t_tdb.is_finite() || !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return None;
        }
        let intensity = cols[4].trim().parse::<u16>().ok()?;
        let classification = cols[5].trim().parse::<u8>().ok()?;
        out.push(LasSample {
            t_tdb,
            x,
            y,
            z,
            intensity,
            classification,
        });
    }
    Some(out)
}

pub fn samples_to_series(records: &[LasSample]) -> Vec<(f64, f64, u32)> {
    let mut out = Vec::with_capacity(records.len() * 5);
    for r in records {
        out.push((r.t_tdb, r.x, COMP_LAS_X));
        out.push((r.t_tdb, r.y, COMP_LAS_Y));
        out.push((r.t_tdb, r.z, COMP_LAS_Z));
        out.push((r.t_tdb, r.intensity as f64, COMP_LAS_INTENSITY));
        out.push((r.t_tdb, r.classification as f64, COMP_LAS_CLASSIFICATION));
    }
    out
}

pub fn parse_tsv(text: &str) -> Option<Vec<(f64, f64, u32)>> {
    let samples = parse_tsv_samples(text)?;
    Some(samples_to_series(&samples))
}

fn parse_legacy_bin(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    if bytes.len() < LEGACY_HEADER_BYTES || bytes[0..4] != MAGIC_LAS {
        return None;
    }
    let count = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != LEGACY_HEADER_BYTES + count * LEGACY_REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(count * 5);
    for i in 0..count {
        let base = LEGACY_HEADER_BYTES + i * LEGACY_REC_BYTES;
        let rec = bytes.get(base..base + LEGACY_REC_BYTES)?;
        let f64_of = |r: std::ops::Range<usize>| {
            rec.get(r)
                .and_then(|x| x.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let t = f64_of(0..8)?;
        let x = f64_of(8..16)?;
        let y = f64_of(16..24)?;
        let z = f64_of(24..32)?;
        if !t.is_finite() || !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return None;
        }
        let intensity = u16::from_le_bytes(rec[32..34].try_into().ok()?);
        let classification = rec[34];
        out.push((t, x, COMP_LAS_X));
        out.push((t, y, COMP_LAS_Y));
        out.push((t, z, COMP_LAS_Z));
        out.push((t, intensity as f64, COMP_LAS_INTENSITY));
        out.push((t, classification as f64, COMP_LAS_CLASSIFICATION));
    }
    Some(out)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    if let Ok(text) = std::str::from_utf8(bytes)
        && let Some(series) = parse_tsv(text)
    {
        return Some(series);
    }
    parse_legacy_bin(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: f64, x: f64, y: f64, z: f64, i: u16, c: u8) -> LasSample {
        LasSample {
            t_tdb: t,
            x,
            y,
            z,
            intensity: i,
            classification: c,
        }
    }

    #[test]
    fn tsv_roundtrip_expands_each_sample_into_five_components() {
        let records = vec![
            sample(3.9e8, 1.4e11, -2.1e10, 6.4e6, 42, 2),
            sample(3.9e8 + 1.0, 1.4e11 + 1.0, -2.1e10, 6.4e6, 0, 0),
        ];
        let text = write_tsv(&records).unwrap();
        assert_eq!(parse_tsv_samples(&text).unwrap(), records);
        let series = parse_series(text.as_bytes()).unwrap();
        assert_eq!(series.len(), 10);
        assert_eq!(series[0], (3.9e8, 1.4e11, COMP_LAS_X));
        assert_eq!(series[1], (3.9e8, -2.1e10, COMP_LAS_Y));
        assert_eq!(series[2], (3.9e8, 6.4e6, COMP_LAS_Z));
        assert_eq!(series[3], (3.9e8, 42.0, COMP_LAS_INTENSITY));
        assert_eq!(series[4], (3.9e8, 2.0, COMP_LAS_CLASSIFICATION));
        assert_eq!(series[5], (3.9e8 + 1.0, 1.4e11 + 1.0, COMP_LAS_X));
        assert_eq!(series[9], (3.9e8 + 1.0, 0.0, COMP_LAS_CLASSIFICATION));
    }

    #[test]
    fn zero_intensity_and_zero_classification_roundtrip_as_measured() {
        let text = write_tsv(&[sample(3.9e8, 0.0, -1.0, 2.0, 0, 0)]).unwrap();
        let series = parse_tsv(&text).unwrap();
        assert_eq!(series[3], (3.9e8, 0.0, COMP_LAS_INTENSITY));
        assert_eq!(series[4], (3.9e8, 0.0, COMP_LAS_CLASSIFICATION));
    }

    #[test]
    fn negative_pre_j2000_epoch_roundtrips() {
        let text = write_tsv(&[sample(-3.1e8, 1.0, 2.0, 3.0, 7, 1)]).unwrap();
        let series = parse_tsv(&text).unwrap();
        assert_eq!(series[0], (-3.1e8, 1.0, COMP_LAS_X));
    }

    #[test]
    fn parse_rejects_truncated_and_malformed_tsv() {
        let text = write_tsv(&[sample(1.0, 1.0, 2.0, 3.0, 7, 1)]).unwrap();
        assert!(parse_tsv_samples(&text[..text.len() - 1]).is_none());
        assert!(parse_tsv("X").is_none());
        assert!(parse_tsv("t_tdb_s\tx_icrs_m\ty_icrs_m\tz_icrs_m\tintensity_dn\tclassification\n1\t2\t3\t4\t70000\t1\n").is_none());
    }

    #[test]
    fn write_rejects_non_finite_sample_fields() {
        assert!(write_tsv(&[sample(f64::NAN, 1.0, 2.0, 3.0, 7, 1)]).is_none());
        assert!(write_tsv(&[sample(1.0, f64::INFINITY, 2.0, 3.0, 7, 1)]).is_none());
    }
}
