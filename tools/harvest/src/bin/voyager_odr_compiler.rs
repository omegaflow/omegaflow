use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::voyager_odr::{RECORD_BYTES, parse_odr, parse_series_year, split_records};
use omegaflow::cdn::keep_local;

const NETLOC: &str = "pds-ppi.igpp.ucla.edu";

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn name_of(source: &str) -> String {
    let mut base = source;
    if let Some((_, tail)) = source.rsplit_once('/') {
        base = tail;
    }
    match base.split_once('?') {
        Some((head, _)) => head,
        None => base,
    }
    .to_string()
}

fn year_of_label(bytes: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(bytes).ok()?;
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("START_TIME") else {
            continue;
        };
        let eq = rest.find('=')?;
        let value = rest[eq + 1..].trim();
        let year = value.split('-').next()?.trim();
        return year.parse().ok();
    }
    None
}

fn index_rows(text: &str) -> Option<Vec<(String, String, u16)>> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let fields: Vec<String> = line
            .split(',')
            .map(|f| f.trim().trim_matches('"').trim().to_string())
            .collect();
        if fields.len() < 7 || !fields[2].ends_with(".ODR") {
            continue;
        }
        let year = fields[6].split('-').next()?.parse().ok()?;
        rows.push((fields[1].clone(), fields[2].clone(), year));
    }
    Some(rows)
}

fn write_raw_dir(entries: &[(Vec<u8>, String, u16)], out_dir: &str) -> bool {
    if std::fs::create_dir_all(out_dir).is_err() {
        eprintln!("create {out_dir} void");
        return false;
    }
    let mut manifest = String::new();
    for (bytes, name, year) in entries {
        let (complete, _) = split_records(bytes.len());
        let raw = &bytes[..complete * RECORD_BYTES];
        if parse_odr(raw).is_none() {
            eprintln!("{name}: ODR decode void");
            return false;
        }
        if parse_series_year(raw, *year).is_none() {
            eprintln!("{name}: ODR time decode void");
            return false;
        }
        let path = format!("{out_dir}/{name}");
        if std::fs::write(&path, raw).is_err() {
            eprintln!("write {path} void");
            return false;
        }
        manifest.push_str(&format!("{name} {year} {}\n", raw.len()));
    }
    std::fs::write(format!("{out_dir}/manifest.txt"), manifest.as_bytes()).is_ok()
}

fn run_index(args: &[String]) {
    let Some(index_path) = arg_value(args, "--index") else {
        return;
    };
    let Some(base) = arg_value(args, "--base") else {
        eprintln!("--index <INDEX.TAB> requires --base <dataset-url>");
        std::process::exit(1);
    };
    let out = match arg_value(args, "--out") {
        Some(v) => v,
        None => "sources/pds-ppi.igpp.ucla.edu/voyager_odr".to_string(),
    };
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let dir = arg_value(args, "--dir");
    let text = match omegaflow::archivar::fetch::read_text_source(&index_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("read {index_path} returned void: {e}");
            std::process::exit(1);
        }
    };
    let Some(rows) = index_rows(&text) else {
        eprintln!("{index_path}: index parse void");
        std::process::exit(1);
    };
    if rows.is_empty() {
        eprintln!("{index_path}: no .ODR rows");
        std::process::exit(1);
    }
    let base_trim = base.trim_end_matches('/');
    let mut entries: Vec<(Vec<u8>, String, u16)> = Vec::new();
    let mut trailing_total = 0usize;
    for (path, name, year) in rows {
        let dir_of = match path.rsplit_once('/') {
            Some((d, _)) => d,
            None => "",
        };
        let url = format!("{base_trim}{dir_of}/{name}");
        let bytes = match &dir {
            Some(d) => std::fs::read(format!("{d}/{name}")).ok(),
            None => fetch_raw_bytes(&url),
        };
        let Some(bytes) = bytes else {
            eprintln!("{name}: read void at {url}");
            std::process::exit(1);
        };
        let (complete, trailing) = split_records(bytes.len());
        if complete == 0 {
            eprintln!(
                "{name}: {} byte(s) shorter than one ODR record",
                bytes.len()
            );
            std::process::exit(1);
        }
        trailing_total += trailing;
        entries.push((bytes[..complete * RECORD_BYTES].to_vec(), name, year));
    }
    if !write_raw_dir(&entries, &out) {
        std::process::exit(1);
    }
    let total_bytes: usize = entries.iter().map(|(b, _, _)| b.len()).sum();
    eprintln!(
        "{out}: {} raw .ODR file(s) written ({} bytes, {} trailing byte(s) dropped)",
        entries.len(),
        total_bytes,
        trailing_total
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
    std::process::exit(0);
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    run_index(&args);
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => "sources/pds-ppi.igpp.ucla.edu/voyager_odr".to_string(),
    };
    let (bytes, source) = match arg_value(&args, "--input") {
        Some(path) => match std::fs::read(&path) {
            Ok(b) => (b, path),
            Err(e) => {
                eprintln!("read {path} returned void: {e}");
                std::process::exit(1);
            }
        },
        None => match arg_value(&args, "--url") {
            Some(url) => match fetch_raw_bytes(&url) {
                Some(b) => (b, url),
                None => {
                    eprintln!("{url}: fetch void");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("--input <path.ODR> or --url <url> required");
                std::process::exit(1);
            }
        },
    };
    let year = match arg_value(&args, "--year") {
        Some(y) => match y.parse::<u16>() {
            Ok(v) if v > 0 => v,
            _ => {
                eprintln!("--year {y}: not a positive year");
                std::process::exit(1);
            }
        },
        None => match arg_value(&args, "--label-url") {
            Some(url) => match fetch_raw_bytes(&url) {
                Some(lb) => match year_of_label(&lb) {
                    Some(v) => v,
                    None => {
                        eprintln!("{url}: START_TIME year void");
                        std::process::exit(1);
                    }
                },
                None => {
                    eprintln!("{url}: label fetch void");
                    std::process::exit(1);
                }
            },
            None => {
                eprintln!("--year <yyyy> or --label-url <url> required");
                std::process::exit(1);
            }
        },
    };
    let (complete, trailing) = split_records(bytes.len());
    if complete == 0 {
        eprintln!("{} byte(s) shorter than one ODR record", bytes.len());
        std::process::exit(1);
    }
    let raw = bytes[..complete * RECORD_BYTES].to_vec();
    let Some(decoded) = parse_odr(&raw) else {
        eprintln!("ODR decode void");
        std::process::exit(1);
    };
    let name = name_of(&source);
    if !write_raw_dir(&[(raw, name.clone(), year)], &out) {
        std::process::exit(1);
    }
    eprintln!(
        "{out}/{name}: {} ODR record(s) written raw ({} trailing bytes), year {year}",
        decoded.len(),
        trailing
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omegaflow::archivar::voyager_odr::{HEADER_BYTES, SAMPLE_BYTES};

    #[test]
    fn year_of_label_reads_start_time_year() {
        let label = b"PDS_VERSION_ID = PDS3\nSTART_TIME = 1981-08-26T04:05:00.000\nEND\n";
        assert_eq!(year_of_label(label), Some(1981));
    }

    #[test]
    fn name_of_strips_path_and_query() {
        assert_eq!(
            name_of("https://pds-ppi.igpp.ucla.edu/data/VG2-S-RSS-1-ROCC-V1.0/DATA/C0XR13AA.ODR"),
            "C0XR13AA.ODR"
        );
    }

    #[test]
    fn index_rows_reads_measured_index_tab_format() {
        let tab = "DATA_SET_ID,FILE_SPECIFICATION_NAME,PRODUCT_ID,VOLUME_ID,PRODUCT_CREATION_TIME,TARGET_NAME,START_TIME,STOP_TIME\n\
\"VG2-S-RSS-1-ROCC-V1.0\",\"/DATA/C0SR01AA.LBL\",\"C0SR01AA.ODR\",\"VG2_9065 \",1999-06-30T00:00:00Z,\"SATURN\",1981-08-26T03:45:00.000,1981-08-26T03:49:57.000\n";
        let rows = index_rows(tab).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, "C0SR01AA.ODR");
        assert_eq!(rows[0].2, 1981);
    }

    #[test]
    fn raw_odr_record_stays_addressable() {
        let mut raw = vec![0u8; RECORD_BYTES];
        raw[..HEADER_BYTES].copy_from_slice(&[0u8; HEADER_BYTES]);
        raw[HEADER_BYTES..].fill(7);
        assert!(raw.len() >= SAMPLE_BYTES + HEADER_BYTES);
        assert_eq!(split_records(raw.len()), (1, 0));
    }
}
