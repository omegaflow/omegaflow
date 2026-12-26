use crate::archivar::geo::{COMP_KYOTO_PRESSURE, GeoRec};
use crate::archivar::inflate::inflate;
use crate::lsk::days_from_civil;

const KYOTO_LAT: f64 = 35.02938;
const KYOTO_LON: f64 = 135.78347;
const KYOTO_ALT: f64 = 60.82;
const JST_OFFSET_S: f64 = 32400.0;

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

struct ZipEntry {
    name: String,
    method: u16,
    comp_size: usize,
    lho: usize,
}

fn zip_entries(data: &[u8]) -> Option<Vec<ZipEntry>> {
    let mut eocd: Option<usize> = None;
    let lo = data.len().saturating_sub(22 + 65535);
    for i in (lo..data.len()).rev() {
        if i + 4 <= data.len() && data[i..i + 4] == *b"PK\x05\x06" {
            eocd = Some(i);
            break;
        }
    }
    let eo = eocd?;
    let cd_size = le32(data.get(eo + 12..eo + 16)?) as usize;
    let cd_off = le32(data.get(eo + 16..eo + 20)?) as usize;
    let cd = data.get(cd_off..cd_off + cd_size)?;
    let mut entries = Vec::new();
    let mut p = 0usize;
    while p + 46 <= cd.len() {
        if cd[p..p + 4] != *b"PK\x01\x02" {
            break;
        }
        let method = le16(&cd[p + 10..p + 12]);
        let comp_size = le32(&cd[p + 20..p + 24]) as usize;
        let nlen = le16(&cd[p + 28..p + 30]) as usize;
        let xlen = le16(&cd[p + 30..p + 32]) as usize;
        let clen = le16(&cd[p + 32..p + 34]) as usize;
        let lho = le32(&cd[p + 42..p + 46]) as usize;
        let name = String::from_utf8_lossy(&cd[p + 46..p + 46 + nlen]).into_owned();
        entries.push(ZipEntry {
            name,
            method,
            comp_size,
            lho,
        });
        p += 46 + nlen + xlen + clen;
    }
    Some(entries)
}

fn entry_bytes(data: &[u8], e: &ZipEntry) -> Option<Vec<u8>> {
    let lh = data.get(e.lho..e.lho + 30)?;
    let nlen = le16(&lh[26..28]) as usize;
    let xlen = le16(&lh[28..30]) as usize;
    let start = e.lho + 30 + nlen + xlen;
    let raw = data.get(start..start + e.comp_size)?;
    if e.method == 0 {
        Some(raw.to_vec())
    } else {
        inflate(raw)
    }
}

pub fn parse_pressure(text: &str) -> Vec<(f64, f64)> {
    let mut samples = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 8 {
            continue;
        }
        let (Ok(year), Ok(month), Ok(day), Ok(hour), Ok(minute), Ok(second), Ok(hpa)) = (
            cols[0].parse::<i64>(),
            cols[1].parse::<i64>(),
            cols[2].parse::<i64>(),
            cols[3].parse::<i64>(),
            cols[4].parse::<i64>(),
            cols[5].parse::<f64>(),
            cols[7].parse::<f64>(),
        ) else {
            continue;
        };
        let Some(days) = days_from_civil(year, month, day) else {
            continue;
        };
        let unix = days as f64 * 86400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0 + second
            - JST_OFFSET_S;
        samples.push((unix, hpa));
    }
    samples
}

pub fn parse_zip_with(
    archive: &[u8],
    lsk: &crate::lsk::LeapSeconds,
) -> Option<Vec<GeoRec>> {
    let entries = zip_entries(archive)?;
    let members: Vec<&ZipEntry> = entries
        .iter()
        .filter(|e| e.name.starts_with("data/") && e.name.ends_with(".txt"))
        .collect();
    if members.is_empty() {
        return None;
    }
    let mut records: Vec<GeoRec> = Vec::new();
    for e in &members {
        let Some(bytes) = entry_bytes(archive, e) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for (unix, hpa) in parse_pressure(&text) {
            if !hpa.is_finite() || hpa <= 0.0 {
                continue;
            }
            let Some(t) = lsk.unix_to_tdb(unix) else {
                continue;
            };
            records.push(GeoRec {
                t,
                lat: KYOTO_LAT,
                lon: KYOTO_LON,
                alt: KYOTO_ALT,
                freq: 0.0,
                bin_width: 0.0,
                val: hpa,
                comp: COMP_KYOTO_PRESSURE,
                station: 0,
            });
        }
    }
    if records.is_empty() {
        return None;
    }
    records.sort_by(|a, b| a.t.total_cmp(&b.t));
    Some(records)
}

pub fn parse_zip(archive: &[u8]) -> Option<Vec<GeoRec>> {
    let lsk = crate::archivar::embedded_lsk()?;
    parse_zip_with(archive, &lsk)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_zip(name: &str, content: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let crc = 0u32;
        let name_b = name.as_bytes();
        let local = out.len();
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(content);
        let cd_start = out.len();
        out.extend_from_slice(b"PK\x01\x02");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(local as u32).to_le_bytes());
        out.extend_from_slice(name_b);
        let cd_size = out.len() - cd_start;
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(cd_size as u32).to_le_bytes());
        out.extend_from_slice(&(cd_start as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn raw_zip_pressure_reads_and_converts_jst_to_tdb() {
        let text = b"2022 01 15 09 00 00.0 0 1013.25 20.0 50.0\n2022 01 15 09 00 01.0 0 1013.50 20.0 50.0\n";
        let zip = stored_zip("data/220115.txt", text);
        let recs = parse_zip(&zip).expect("raw zip parses");
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].lat, KYOTO_LAT);
        assert_eq!(recs[0].lon, KYOTO_LON);
        assert_eq!(recs[0].comp, COMP_KYOTO_PRESSURE);
        assert_eq!(recs[0].val, 1013.25);
        assert_eq!(recs[1].val, 1013.50);
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let unix = days_from_civil(2022, 1, 15).unwrap() as f64 * 86400.0;
        let expect = lsk.unix_to_tdb(unix).unwrap();
        assert!((recs[0].t - expect).abs() < 1e-6);
        assert!(parse_zip(b"data/220115.txt").is_none());
    }
}
