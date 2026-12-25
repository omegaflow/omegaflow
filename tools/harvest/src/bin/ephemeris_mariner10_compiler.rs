use omegaflow::archivar::bsp_reader::daf::DafFile;
use omegaflow::archivar::bsp_reader::spk::SpkFile;


fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn swap_u32_at(data: &mut [u8], off: usize) {
    data[off..off + 4].reverse();
}

fn swap_words(data: &mut [u8], start: usize) {
    let mut i = start;
    while i + 8 <= data.len() {
        data[i..i + 8].reverse();
        i += 8;
    }
}

fn normalize_legacy(path: &str) -> Result<String, String> {
    let mut data = std::fs::read(path).map_err(|e| format!("read {path} returned void: {e}"))?;
    if data.len() < 4096 || !data.len().is_multiple_of(1024) {
        return Err(format!(
            "{path}: {} bytes — no DAF record grid (1024 B), the normalize stays absent",
            data.len()
        ));
    }
    data[0..8].copy_from_slice(b"DAF/SPK ");
    swap_u32_at(&mut data, 8);
    swap_u32_at(&mut data, 12);
    swap_u32_at(&mut data, 76);
    swap_u32_at(&mut data, 80);
    swap_u32_at(&mut data, 84);
    data[88..96].copy_from_slice(b"LTL-IEEE");
    swap_words(&mut data, 3072);
    let shim = format!("{path}.dafnorm.bsp");
    std::fs::write(&shim, &data).map_err(|e| format!("write {shim} returned void: {e}"))?;
    Ok(shim)
}

fn open_daf(path: &str) -> Result<(DafFile, Option<String>), String> {
    match SpkFile::open(path) {
        Ok(_) => DafFile::open(path)
            .map(|d| (d, None))
            .map_err(|e| format!("daf open {path}: {e:?}")),
        Err(_) => {
            eprintln!(
                "{path}: legacy DAF — normalizing a temp copy (big-endian words to little-endian, record 1 stamps rewritten, comment records 2-3 untouched); the segment bytes stay untouched in content"
            );
            let shim = normalize_legacy(path)?;
            let daf = DafFile::open(&shim).map_err(|e| format!("daf open {shim}: {e:?}"))?;
            Ok((daf, Some(shim)))
        }
    }
}

fn dump(path: &str, n: usize) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| format!("read {path} returned void: {e}"))?;
    let take = n.min(data.len());
    for (i, row) in data[..take].chunks(16).enumerate() {
        let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
        let ascii: String = row
            .iter()
            .map(|&b| {
                if (0x20..0x7f).contains(&b) {
                    b as char
                } else {
                    '.'
                }
            })
            .collect();
        eprintln!("{:04x}  {:<48}  {}", i * 16, hex.join(" "), ascii);
    }
    Ok(())
}

fn summaries(path: &str) -> Result<(), String> {
    let (daf, _) = open_daf(path)?;
    let sums = daf.summaries().map_err(|e| format!("summaries: {e:?}"))?;
    eprintln!("{} summary record(s)", sums.len());
    for s in sums {
        eprintln!(
            "  doubles {:?} ints {:?} name {:?}",
            s.doubles, s.integers, s.name
        );
    }
    Ok(())
}

fn peek(path: &str, start: u32, end: u32) -> Result<(), String> {
    let (daf, _) = open_daf(path)?;
    let data = daf
        .read_doubles(start, end)
        .map_err(|e| format!("read_doubles({start},{end}): {e:?}"))?;
    eprintln!("doubles {start}..{end}: {} values", data.len());
    for (i, v) in data.iter().enumerate() {
        eprintln!("  [{:>4}] {:.6}", start as usize + i, v);
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(path) = arg_value(&args, "--dump") {
        let n = match arg_value(&args, "--bytes").and_then(|v| v.parse().ok()) {
            Some(v) => v,
            None => 128,
        };
        if let Err(msg) = dump(&path, n) {
            eprintln!("ephemeris_mariner10_compiler: {msg}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(path) = arg_value(&args, "--summaries") {
        if let Err(msg) = summaries(&path) {
            eprintln!("ephemeris_mariner10_compiler: {msg}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(path) = arg_value(&args, "--peek") {
        let start = match arg_value(&args, "--start").and_then(|v| v.parse::<u32>().ok()) {
            Some(v) => v,
            None => {
                eprintln!("--start absent; the dump starts at offset 0");
                0
            }
        };
        let end = match arg_value(&args, "--end").and_then(|v| v.parse::<u32>().ok()) {
            Some(v) => v,
            None => start,
        };
        if let Err(msg) = peek(&path, start, end) {
            eprintln!("ephemeris_mariner10_compiler: {msg}");
            std::process::exit(1);
        }
        return;
    }
    eprintln!(
        "usage: ephemeris_mariner10_compiler --dump <file> [--bytes N] | --summaries <file> | --peek <file> [--start N] [--end N]"
    );
    std::process::exit(2);
}
