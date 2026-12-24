use std::fs;
use std::io::{Read, Write};

use crate::archivar::bsp_reader::daf::DafFile;
use crate::archivar::motion::chebyshev_eval_slice;

pub const MAGIC: &[u8; 4] = b"EPHS";
pub const VERSION: u32 = 1;

#[derive(Clone)]
pub struct Slice {
    pub target: i32,
    pub center: i32,
    pub data_type: i32,
    pub start_et: f64,
    pub end_et: f64,
    pub words: Vec<f64>,
    pub degree: usize,
    pub axes: usize,
}

impl Slice {
    pub fn record_len(&self) -> usize {
        if self.data_type == 20
            && let Some(rsize) = type20_rsize(&self.words)
        {
            return rsize;
        }
        2 + self.axes * (self.degree + 1)
    }

    pub fn covers(&self, et: f64) -> bool {
        self.start_et <= et && et <= self.end_et
    }

    pub fn state(&self, et: f64) -> Option<[f64; 3]> {
        if self.data_type == 20 {
            return type20_state(&self.words, et);
        }
        let record = self.record_len();
        if record == 0 {
            return None;
        }
        let count = self.words.len() / record;
        for index in 0..count {
            let base = index * record;
            let mid = self.words[base];
            let radius = self.words[base + 1];
            if (et - mid).abs() > radius {
                continue;
            }
            let tau = (et - mid) / radius;
            let width = self.degree + 1;
            let mut out = [0.0; 3];
            for (axis, slot) in out.iter_mut().enumerate() {
                let from = base + 2 + axis * width;
                *slot = chebyshev_eval_slice(&self.words[from..from + width], tau);
            }
            return Some(out);
        }
        None
    }

    pub fn same_as(&self, other: &Slice) -> bool {
        self.target == other.target
            && self.center == other.center
            && self.data_type == other.data_type
            && self.start_et == other.start_et
            && self.end_et == other.end_et
            && self.degree == other.degree
            && self.axes == other.axes
            && self.words == other.words
    }
}

fn type20_rsize(words: &[f64]) -> Option<usize> {
    let len = words.len();
    if len < 7 {
        return None;
    }
    let rsize = words[len - 2];
    if !(rsize.is_finite() && rsize >= 6.0) {
        return None;
    }
    Some(rsize as usize)
}

fn type20_count(words: &[f64]) -> Option<usize> {
    let len = words.len();
    if len < 7 {
        return None;
    }
    let count = words[len - 1];
    if !(count.is_finite() && count >= 1.0) {
        return None;
    }
    Some(count as usize)
}

fn type20_state(words: &[f64], et: f64) -> Option<[f64; 3]> {
    let len = words.len();
    if len < 7 {
        return None;
    }
    let dscale = words[len - 7];
    let tscale = words[len - 6];
    let initjd = words[len - 5];
    let initfr = words[len - 4];
    let intlen = words[len - 3];
    let rsize = type20_rsize(words)?;
    let count = type20_count(words)?;
    if dscale <= 0.0 || tscale <= 0.0 || intlen <= 0.0 {
        return None;
    }
    let epoch0 = (initjd + initfr - crate::archivar::ephemeris::J2000_EPOCH) * 86_400.0;
    let record_len = intlen * 86_400.0;
    let idx = ((et - epoch0) / record_len)
        .floor()
        .clamp(0.0, (count - 1) as f64) as usize;
    let start = idx * rsize;
    if start + rsize > len - 7 {
        return None;
    }
    let rec = &words[start..start + rsize];
    let mid = epoch0 + (idx as f64 + 0.5) * record_len;
    let radius = record_len / 2.0;
    let s = (et - mid) / radius;
    let n = rsize / 3 - 1;
    let mut ts = vec![0.0_f64; n + 1];
    let mut tz = vec![0.0_f64; n + 1];
    ts[0] = 1.0;
    tz[0] = 1.0;
    if n >= 1 {
        ts[1] = s;
    }
    for k in 2..=n {
        ts[k] = 2.0 * s * ts[k - 1] - ts[k - 2];
    }
    for k in 2..=n {
        tz[k] = -tz[k - 2];
    }
    let vel_scale = dscale / tscale;
    let pos_scale = dscale;
    let mut pos = [0.0; 3];
    for (axis, slot) in pos.iter_mut().enumerate() {
        let block = axis * rsize / 3;
        let coef = &rec[block..block + n];
        let mid_pos = rec[block + n];
        let mut integral = 0.0_f64;
        for (j, &c) in coef.iter().enumerate() {
            let term = match j {
                0 => ts[1],
                1 => (s * s) / 2.0,
                _ => {
                    0.5 * ((ts[j + 1] - tz[j + 1]) / (j as f64 + 1.0)
                        - (ts[j - 1] - tz[j - 1]) / (j as f64 - 1.0))
                }
            };
            integral += c * term;
        }
        *slot = mid_pos * pos_scale + radius * integral * vel_scale;
    }
    Some(pos)
}

pub fn record_from_trailer(words: &[f64], axes: usize) -> Option<usize> {
    let len = words.len();
    if len < 4 {
        return None;
    }
    let intlen = words[len - 3];
    let rsize = words[len - 2];
    let count = words[len - 1];
    if intlen.is_nan() || intlen <= 0.0 {
        return None;
    }
    if !(rsize.is_finite() && count.is_finite()) || rsize.fract() != 0.0 || count.fract() != 0.0 {
        return None;
    }
    if !(2.0..=64.0).contains(&rsize) || count < 1.0 {
        return None;
    }
    let record = rsize as usize;
    let n = count as usize;
    if !(record - 2).is_multiple_of(axes) {
        return None;
    }
    let covered = record.checked_mul(n)?.checked_add(4)?;
    if covered > len || len - covered >= record {
        return None;
    }
    Some((record - 2) / axes - 1)
}

pub fn find_record(
    words: &[f64],
    size: usize,
    axes: usize,
    start_et: f64,
    end_et: f64,
) -> Option<(usize, usize)> {
    for width in 1..=48usize {
        let record = 2 + axes * width;
        if size < record {
            continue;
        }
        let count = size / record;
        if count == 0 {
            continue;
        }
        let mid0 = words[0];
        let radius0 = words[1];
        if radius0.is_nan() || radius0 <= 0.0 {
            continue;
        }
        if count == 1 {
            if mid0 - radius0 <= start_et + 1.0 && mid0 + radius0 >= end_et - 1.0 {
                return Some((record, width - 1));
            }
            continue;
        }
        if (mid0 - radius0 - start_et).abs() > 1.0 {
            continue;
        }
        let mid1 = words[record];
        let radius1 = words[record + 1];
        if radius1.is_nan() || radius1 <= 0.0 || mid1 <= mid0 {
            continue;
        }
        let expected = radius0 + radius1;
        if (mid1 - mid0 - expected).abs() > 0.01 * expected {
            continue;
        }
        let base = (count - 1) * record;
        let mid_last = words[base];
        let radius_last = words[base + 1];
        if radius_last.is_nan() || radius_last <= 0.0 || mid_last <= mid1 {
            continue;
        }
        let ends_at_end = (mid_last + radius_last - end_et).abs() <= 1.0;
        let begins_at_end = (mid_last - radius_last - end_et).abs() <= 1.0;
        if !ends_at_end && !begins_at_end {
            continue;
        }
        return Some((record, width - 1));
    }
    None
}

pub fn slice_kernel(kernel: &str) -> std::io::Result<(Vec<Slice>, usize)> {
    let bytes = fs::read(kernel)?;
    let daf = DafFile::from_data(bytes).map_err(|e| std::io::Error::other(format!("{e:?}")))?;
    let spk = crate::archivar::bsp_reader::spk::SpkFile::open(kernel)
        .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
    let mut slices = Vec::new();
    let mut unsupported = 0usize;
    for seg in spk.segments() {
        let words = match daf.read_doubles(seg.start_addr, seg.end_addr) {
            Ok(w) => w,
            Err(_) => continue,
        };
        if seg.data_type == 20 {
            let Some(rsize) = type20_rsize(&words) else {
                unsupported += 1;
                continue;
            };
            let Some(count) = type20_count(&words) else {
                unsupported += 1;
                continue;
            };
            if words.len() < 7 + rsize * count || rsize < 6 || !(rsize - 3).is_multiple_of(3) {
                unsupported += 1;
                continue;
            }
            slices.push(Slice {
                target: seg.target,
                center: seg.center,
                data_type: 20,
                start_et: seg.start_et,
                end_et: seg.end_et,
                words,
                degree: rsize / 3 - 2,
                axes: 3,
            });
            continue;
        }
        if !matches!(seg.data_type, 2 | 3) {
            unsupported += 1;
            continue;
        }
        let size = (seg.end_addr - seg.start_addr + 1) as usize;
        let axes = if seg.data_type == 2 { 3 } else { 6 };
        let degree = match record_from_trailer(&words, axes) {
            Some(degree) => degree,
            None => match find_record(&words, size, axes, seg.start_et, seg.end_et) {
                Some((_record, degree)) => degree,
                None => continue,
            },
        };
        slices.push(Slice {
            target: seg.target,
            center: seg.center,
            data_type: seg.data_type,
            start_et: seg.start_et,
            end_et: seg.end_et,
            words,
            degree,
            axes,
        });
    }
    Ok((slices, unsupported))
}

pub fn chain_pairs(slices: &[Slice], target: i32, et: f64) -> Vec<(i32, i32)> {
    let mut pairs = Vec::new();
    let mut cur = target;
    for _ in 0..32 {
        if cur == 0 {
            break;
        }
        let Some(slice) = slices.iter().find(|s| s.target == cur && s.covers(et)) else {
            break;
        };
        pairs.push((slice.target, slice.center));
        cur = slice.center;
    }
    pairs
}

pub fn chain_position(slices: &[Slice], target: i32, et: f64) -> Option<[f64; 3]> {
    let mut cur = target;
    let mut total = [0.0_f64; 3];
    let mut reached = false;
    for _ in 0..32 {
        if cur == 0 {
            reached = true;
            break;
        }
        let slice = slices.iter().find(|s| s.target == cur && s.covers(et))?;
        let state = slice.state(et)?;
        for axis in 0..3 {
            total[axis] += state[axis];
        }
        cur = slice.center;
    }
    if reached { Some(total) } else { None }
}

pub fn write_container(path: &str, slices: &[Slice]) -> std::io::Result<()> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(slices.len() as u32).to_le_bytes());
    for slice in slices {
        out.extend_from_slice(&slice.target.to_le_bytes());
        out.extend_from_slice(&slice.center.to_le_bytes());
        out.extend_from_slice(&slice.data_type.to_le_bytes());
        out.extend_from_slice(&slice.start_et.to_le_bytes());
        out.extend_from_slice(&slice.end_et.to_le_bytes());
        out.extend_from_slice(&(slice.degree as u32).to_le_bytes());
        out.extend_from_slice(&(slice.axes as u32).to_le_bytes());
        out.extend_from_slice(&(slice.words.len() as u32).to_le_bytes());
        for word in &slice.words {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
    let mut file = fs::File::create(path)?;
    file.write_all(&out)
}

pub fn read_container(path: &str) -> std::io::Result<Vec<Slice>> {
    let mut file = fs::File::open(path)?;
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    if data.len() < 12 || &data[0..4] != MAGIC {
        return Err(std::io::Error::other("not an EPHS container"));
    }
    let version = u32::from_le_bytes(
        data[4..8]
            .try_into()
            .map_err(|_| std::io::Error::other("version"))?,
    );
    if version != VERSION {
        return Err(std::io::Error::other("unknown EPHS version"));
    }
    let count = u32::from_le_bytes(
        data[8..12]
            .try_into()
            .map_err(|_| std::io::Error::other("count"))?,
    ) as usize;
    let mut at = 12usize;
    let mut slices = Vec::with_capacity(count);
    for _ in 0..count {
        let need = 40usize;
        if at + need > data.len() {
            return Err(std::io::Error::other("truncated segment head"));
        }
        let target = i32::from_le_bytes(
            data[at..at + 4]
                .try_into()
                .map_err(|_| std::io::Error::other("target"))?,
        );
        let center = i32::from_le_bytes(
            data[at + 4..at + 8]
                .try_into()
                .map_err(|_| std::io::Error::other("center"))?,
        );
        let data_type = i32::from_le_bytes(
            data[at + 8..at + 12]
                .try_into()
                .map_err(|_| std::io::Error::other("type"))?,
        );
        let start_et = f64::from_le_bytes(
            data[at + 12..at + 20]
                .try_into()
                .map_err(|_| std::io::Error::other("start"))?,
        );
        let end_et = f64::from_le_bytes(
            data[at + 20..at + 28]
                .try_into()
                .map_err(|_| std::io::Error::other("end"))?,
        );
        let degree = u32::from_le_bytes(
            data[at + 28..at + 32]
                .try_into()
                .map_err(|_| std::io::Error::other("degree"))?,
        ) as usize;
        let axes = u32::from_le_bytes(
            data[at + 32..at + 36]
                .try_into()
                .map_err(|_| std::io::Error::other("axes"))?,
        ) as usize;
        let words = u32::from_le_bytes(
            data[at + 36..at + 40]
                .try_into()
                .map_err(|_| std::io::Error::other("words"))?,
        ) as usize;
        at += need;
        if at + words * 8 > data.len() {
            return Err(std::io::Error::other("truncated segment words"));
        }
        let mut values = Vec::with_capacity(words);
        for i in 0..words {
            let from = at + i * 8;
            values.push(f64::from_le_bytes(
                data[from..from + 8]
                    .try_into()
                    .map_err(|_| std::io::Error::other("word"))?,
            ));
        }
        at += words * 8;
        slices.push(Slice {
            target,
            center,
            data_type,
            start_et,
            end_et,
            words: values,
            degree,
            axes,
        });
    }
    Ok(slices)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant_slice(target: i32, center: i32, value: f64) -> Slice {
        Slice {
            target,
            center,
            data_type: 2,
            start_et: 0.0,
            end_et: 10.0,
            words: vec![5.0, 5.0, value, 0.0, 0.0],
            degree: 0,
            axes: 3,
        }
    }

    #[test]
    fn chain_sums_verbatim_slices() {
        let slices = [constant_slice(399, 3, 2.0), constant_slice(3, 0, 1.0)];
        let position = chain_position(&slices, 399, 5.0).expect("chain resolves");
        assert_eq!(position, [3.0, 0.0, 0.0]);
    }

    #[test]
    fn the_trailer_names_the_record_and_the_count() {
        let mut words = vec![0.0; 12];
        words[9] = 30.0;
        words[10] = 8.0;
        words[11] = 1.0;
        assert_eq!(record_from_trailer(&words, 3), Some(1));
    }

    #[test]
    fn a_fractional_trailer_is_not_a_trailer() {
        let mut words = vec![0.0; 12];
        words[9] = 1.0;
        words[10] = 0.5;
        words[11] = 1.0;
        assert_eq!(record_from_trailer(&words, 3), None);
    }

    #[test]
    fn a_single_record_may_cover_more_than_the_segment() {
        let words = [10.0, 20.0, 0.0, 0.0, 0.0, 0.0];
        assert_eq!(find_record(&words, words.len(), 3, 0.0, 5.0), Some((5, 0)));
    }

    #[test]
    fn record_found_when_a_spare_record_begins_at_the_segment_end() {
        let words = [
            10.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 30.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            50.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        assert_eq!(find_record(&words, words.len(), 3, 0.0, 40.0), Some((8, 1)));
    }

    #[test]
    fn container_round_trips_words() {
        let slices = [constant_slice(399, 3, 2.0), constant_slice(3, 0, 1.0)];
        let path = std::env::temp_dir().join(format!(
            "omegaflow-ephs-{}-{}.bin",
            std::process::id(),
            "test"
        ));
        let path = path.to_string_lossy().to_string();
        write_container(&path, &slices).expect("write");
        let read = read_container(&path).expect("read");
        let _ = fs::remove_file(&path);
        assert_eq!(read.len(), 2);
        assert!(read[0].same_as(&slices[0]));
        assert!(read[1].same_as(&slices[1]));
    }
}
