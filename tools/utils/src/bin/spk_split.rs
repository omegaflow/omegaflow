use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read};

use omegaflow::bsp_reader::daf::RECORD_BYTES;

const ET_MIN: f64 = -315_538_891_200.0;
const ET_MAX: f64 = 220_898_664_000.0;
const SEGMENTS_PER_BODY: usize = 4;

#[derive(Clone)]
struct SegInfo {
    target: i32,
    start_et: f64,
    end_et: f64,
    start_addr: u32,
    end_addr: u32,
}

fn fail(msg: String) -> ! {
    eprintln!("spk_split: {}", msg);
    std::process::exit(1);
}

fn read_record_soft(src: &mut dyn Read, buf: &mut [u8; RECORD_BYTES], rec_no: u32) -> Option<()> {
    let mut filled = 0;
    while filled < RECORD_BYTES {
        match src.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) => fail(format!("reading record {}: {}", rec_no, e)),
        }
    }
    if filled == 0 {
        return None;
    }
    if filled < RECORD_BYTES {
        fail(format!(
            "stream ended inside record {}: {} of {} bytes arrived",
            rec_no, filled, RECORD_BYTES
        ));
    }
    Some(())
}

fn parse_file_record(file_record: &[u8; RECORD_BYTES]) -> (usize, usize, u32) {
    let idword = &file_record[0..8];
    if !idword.starts_with(b"DAF/") {
        fail(format!(
            "the stream's first record carries the identifier {:?}",
            idword
        ));
    }
    let locfmt = &file_record[88..96];
    if locfmt != b"LTL-IEEE" {
        fail(format!(
            "the stream's first record carries the format {:?}",
            locfmt
        ));
    }
    let nd = u32::from_le_bytes(file_record[8..12].try_into().unwrap()) as usize;
    let ni = u32::from_le_bytes(file_record[12..16].try_into().unwrap()) as usize;
    let fward = u32::from_le_bytes(file_record[76..80].try_into().unwrap());
    (nd, ni, fward)
}

struct SummaryRecord {
    next: u32,
    summaries: Vec<(Vec<f64>, Vec<i32>)>,
}

fn parse_summary_record(bytes: &[u8; RECORD_BYTES], nd: usize, ni: usize) -> SummaryRecord {
    let next = f64::from_le_bytes(bytes[0..8].try_into().unwrap()) as u32;
    let nsum = f64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
    let ss = nd + ni.div_ceil(2);
    let mut summaries = Vec::with_capacity(nsum);
    for i in 0..nsum {
        let off = 24 + i * ss * 8;
        if off + ss * 8 > RECORD_BYTES {
            fail(format!(
                "summary record carries {} summaries past the record edge",
                nsum
            ));
        }
        let mut doubles = Vec::with_capacity(nd);
        for k in 0..nd {
            doubles.push(f64::from_le_bytes(
                bytes[off + k * 8..off + (k + 1) * 8].try_into().unwrap(),
            ));
        }
        let mut integers = Vec::with_capacity(ni);
        let int_start = off + nd * 8;
        for k in 0..ni {
            integers.push(i32::from_le_bytes(
                bytes[int_start + k * 4..int_start + (k + 1) * 4]
                    .try_into()
                    .unwrap(),
            ));
        }
        summaries.push((doubles, integers));
    }
    SummaryRecord { next, summaries }
}

fn seg_from_summary(summary: &(Vec<f64>, Vec<i32>)) -> Option<SegInfo> {
    let (doubles, integers) = summary;
    if doubles.len() < 2 || integers.len() < 6 {
        return None;
    }
    Some(SegInfo {
        target: integers[0],
        start_et: doubles[0],
        end_et: doubles[1],
        start_addr: integers[4] as u32,
        end_addr: integers[5] as u32,
    })
}

fn read_record_partial(src: &mut dyn Read, buf: &mut [u8; RECORD_BYTES], rec_no: u32) -> usize {
    let mut filled = 0;
    while filled < RECORD_BYTES {
        match src.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) => fail(format!("reading record {}: {}", rec_no, e)),
        }
    }
    filled
}

fn run_list(src: &mut dyn Read) {
    let mut reader = BufReader::with_capacity(1 << 20, src);
    let mut rec = [0u8; RECORD_BYTES];
    if read_record_partial(&mut reader, &mut rec, 1) < RECORD_BYTES {
        fail("the stream carries no full first record".to_string());
    }
    let (nd, ni, fward) = parse_file_record(&rec);
    let mut rec_no: u32 = 1;
    let mut next_summary: u32 = fward;
    let mut targets: BTreeMap<i32, Vec<SegInfo>> = BTreeMap::new();
    let mut total_segments = 0usize;
    let mut truncated: Option<u32> = None;
    loop {
        if truncated.is_some() {
            break;
        }
        if next_summary != 0 {
            while rec_no + 1 < next_summary {
                let got = read_record_partial(&mut reader, &mut rec, rec_no + 1);
                rec_no += 1;
                if got < RECORD_BYTES {
                    if got > 0 {
                        truncated = Some(rec_no);
                    }
                    break;
                }
            }
            if truncated.is_some() {
                break;
            }
            if read_record_partial(&mut reader, &mut rec, rec_no + 1) < RECORD_BYTES {
                truncated = Some(rec_no + 1);
                break;
            }
            rec_no += 1;
            let summary = parse_summary_record(&rec, nd, ni);
            {
                let mut min_a = u32::MAX;
                let mut max_a = 0u32;
                for (d, i) in &summary.summaries {
                    if d.len() >= 2 && i.len() >= 6 {
                        min_a = min_a.min(i[4] as u32);
                        max_a = max_a.max(i[5] as u32);
                    }
                }
                eprintln!(
                    "summary record {}: {} summaries, next {}, segment addresses [{},{}]",
                    rec_no,
                    summary.summaries.len(),
                    summary.next,
                    min_a,
                    max_a
                );
            }
            if read_record_partial(&mut reader, &mut rec, rec_no + 1) < RECORD_BYTES {
                truncated = Some(rec_no + 1);
                break;
            }
            rec_no += 1;
            for sum in &summary.summaries {
                if let Some(seg) = seg_from_summary(sum) {
                    targets.entry(seg.target).or_default().push(seg);
                    total_segments += 1;
                }
            }
            if summary.next == 0 {
                next_summary = 0;
                continue;
            }
            if summary.next <= rec_no {
                fail(format!(
                    "summary chain pointer {} does not rise past record {}",
                    summary.next, rec_no
                ));
            }
            next_summary = summary.next;
        } else {
            match read_record_soft(&mut reader, &mut rec, rec_no + 1) {
                Some(()) => rec_no += 1,
                None => break,
            }
        }
    }
    if let Some(rec_no) = truncated {
        eprintln!("list: the stream ended inside record {}", rec_no);
    }
    eprintln!(
        "stream: {} targets, {} segments, {} summaries per target",
        targets.len(),
        total_segments,
        SEGMENTS_PER_BODY
    );
    for (target, segs) in &targets {
        let mut segs = segs.clone();
        segs.sort_by_key(|s| s.start_addr);
        let addr_str: Vec<String> = segs
            .iter()
            .map(|s| format!("[{},{}]", s.start_addr, s.end_addr))
            .collect();
        eprintln!("  target {}: {}", target, addr_str.join(" "));
    }
    let mut contiguous = 0usize;
    let mut full_window = 0usize;
    for (target, segs) in &targets {
        let mut segs = segs.clone();
        segs.sort_by_key(|s| s.start_addr);
        let mut touching = true;
        for w in segs.windows(2) {
            if w[1].start_addr != w[0].end_addr + 1 {
                touching = false;
            }
        }
        if touching {
            contiguous += 1;
        }
        let min_et = segs.iter().map(|s| s.start_et).fold(f64::MAX, f64::min);
        let max_et = segs.iter().map(|s| s.end_et).fold(f64::MIN, f64::max);
        if min_et == ET_MIN && max_et == ET_MAX {
            full_window += 1;
        }
        if segs.len() != SEGMENTS_PER_BODY || !touching || min_et != ET_MIN || max_et != ET_MAX {
            eprintln!(
                "target {}: {} segments, contiguous {}, window [{:.3}, {:.3}]",
                target,
                segs.len(),
                touching,
                min_et,
                max_et
            );
        }
    }
    eprintln!(
        "list: {} targets contiguous, {} with the full longbow window",
        contiguous, full_window
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: spk_split --input <spk> | (stdin) --list");
        std::process::exit(1);
    }
    let mut input: Option<String> = None;
    let mut list_mode = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                input = args.get(i + 1).cloned();
                i += 1;
            }
            "--list" => list_mode = true,
            _ => {}
        }
        i += 1;
    }
    if !list_mode {
        eprintln!("spk_split: raw reader mode is --list");
        std::process::exit(2);
    }
    if let Some(path) = &input {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) => fail(format!("opening {}: {}", path, e)),
        };
        let mut boxed: Box<dyn Read> = Box::new(file);
        run_list(&mut *boxed);
    } else {
        let stdin = std::io::stdin();
        let mut boxed: Box<dyn Read> = Box::new(stdin);
        run_list(&mut *boxed);
    }
}
