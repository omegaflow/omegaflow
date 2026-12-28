use omegaflow::archivar::cdaweb_tec::{CdawebTecRecord, parse_series, parse_tsv, write_tsv};
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdf::{CdfFile, value_present};
use omegaflow::cdn::keep_local;

const FIELDS: usize = 4;
const NETLOC: &str = "cdaweb.gsfc.nasa.gov";
const OUT_PATH: &str = "cdaweb_tec.tsv";
const COMPILER: &str = "tools/harvest/src/bin/cdaweb_tec_compiler.rs";
const TTL_S: f64 = 86400.0;
const CADENCE_S: f64 = 900.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn arg_values(args: &[String], name: &str) -> Vec<String> {
    args.iter()
        .enumerate()
        .filter(|(_, a)| *a == name)
        .filter_map(|(i, _)| args.get(i + 1).cloned())
        .collect()
}

fn type_name(t: u32) -> &'static str {
    match t {
        1 => "CDF_INT1",
        2 => "CDF_INT2",
        4 => "CDF_INT4",
        8 => "CDF_INT8",
        11 => "CDF_UINT1",
        12 => "CDF_UINT2",
        14 => "CDF_UINT4",
        21 => "CDF_REAL4",
        22 => "CDF_REAL8",
        31 => "CDF_EPOCH",
        32 => "CDF_EPOCH16",
        33 => "CDF_TIME_TT2000",
        41 => "CDF_BYTE",
        44 => "CDF_FLOAT",
        45 => "CDF_DOUBLE",
        51 => "CDF_CHAR",
        52 => "CDF_UCHAR",
        _ => "unknown",
    }
}

fn probe(path: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    let file = match CdfFile::parse(&bytes) {
        Ok(f) => f,
        Err(note) => {
            eprintln!("{path}: {:?}", note);
            std::process::exit(1);
        }
    };
    eprintln!(
        "{}: CDF {}.{}.{} encoding {} majority {} {} zVariables {} attributes eof {}",
        path,
        file.version.0,
        file.version.1,
        file.version.2,
        file.encoding,
        file.majority,
        file.vars.len(),
        file.num_att,
        file.eof,
    );
    for var in &file.vars {
        let n_rec = file.var_records(&bytes, var).map(|r| r.len()).ok();
        eprintln!(
            "  var {} {} {} x{} dims {:?} vary {:?} record_vary {} records {:?}",
            var.var_num,
            var.name,
            type_name(var.data_type),
            var.num_elements,
            var.dim_sizes,
            var.dim_vary,
            var.record_vary,
            n_rec,
        );
    }
}

fn to_records(records: &[[f64; FIELDS]]) -> Option<Vec<CdawebTecRecord>> {
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        out.push(CdawebTecRecord {
            lat: r[0],
            lon: r[1],
            tec_tecu: r[2],
            t_unix: r[3],
        });
    }
    Some(out)
}

fn support_values(file: &CdfFile, bytes: &[u8], name: &str) -> Option<Vec<f64>> {
    let var = file.var(name)?;
    let mut records = file.var_records(bytes, var).ok()?;
    if records.len() != 1 {
        return None;
    }
    Some(records.swap_remove(0).1)
}

fn collect(bytes: &[u8], label: &str, records: &mut Vec<[f64; FIELDS]>) {
    let file = match CdfFile::parse(bytes) {
        Ok(f) => f,
        Err(note) => {
            eprintln!("{label}: {:?}", note);
            std::process::exit(1);
        }
    };
    let Some(epoch_var) = file.var("Epoch") else {
        eprintln!("{label}: Epoch absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let epoch = match file.epoch_map(bytes, epoch_var) {
        Ok(m) => m,
        Err(note) => {
            eprintln!("{label}: Epoch: {:?}", note);
            std::process::exit(1);
        }
    };
    let Some(lat_vals) = support_values(&file, bytes, "lat") else {
        eprintln!("{label}: lat absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let Some(lon_vals) = support_values(&file, bytes, "lon") else {
        eprintln!("{label}: lon absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let Some(tec_var) = file.var("tecUQR") else {
        eprintln!("{label}: tecUQR absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let tec_records = match file.var_records(bytes, tec_var) {
        Ok(r) => r,
        Err(note) => {
            eprintln!("{label}: tecUQR: {:?}", note);
            std::process::exit(1);
        }
    };

    let n_lon = lon_vals.len();
    if n_lon == 0 || lat_vals.is_empty() {
        eprintln!("{label}: empty lat/lon grid — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let per = lat_vals.len() * n_lon;

    let mut skipped_epochs = 0usize;
    for (rec, vals) in &tec_records {
        let Some(&t) = epoch.get(rec) else {
            skipped_epochs += 1;
            continue;
        };
        if !value_present(t) || vals.len() != per {
            skipped_epochs += 1;
            continue;
        }
        for (i, &la) in lat_vals.iter().enumerate() {
            if !value_present(la) {
                continue;
            }
            for (j, &lo) in lon_vals.iter().enumerate() {
                if !value_present(lo) {
                    continue;
                }
                let v = vals[i * n_lon + j];
                if !value_present(v) {
                    continue;
                }
                records.push([la, lo, v, t]);
            }
        }
    }
    eprintln!(
        "{label}: {} epochs kept, {} skipped, {} grid points ({} lat x {} lon)",
        tec_records.len() - skipped_epochs,
        skipped_epochs,
        per,
        lat_vals.len(),
        n_lon
    );
}

fn finish(mut records: Vec<[f64; FIELDS]>, out: &str, origin: Option<&str>) {
    if records.is_empty() {
        eprintln!("no records — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    records.sort_by(|a, b| {
        a[3].total_cmp(&b[3])
            .then(a[0].total_cmp(&b[0]))
            .then(a[1].total_cmp(&b[1]))
            .then(a[2].total_cmp(&b[2]))
    });

    let Some(t_records) = to_records(&records) else {
        eprintln!("record conversion void — the TSV stays unwritten");
        std::process::exit(1);
    };
    let Some(text) = write_tsv(&t_records) else {
        eprintln!("a record is not finite — the TSV stays unwritten");
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(out, &text).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    let v_min = records.iter().map(|r| r[2]).fold(f64::INFINITY, f64::min);
    let v_max = records
        .iter()
        .map(|r| r[2])
        .fold(f64::NEG_INFINITY, f64::max);
    let t_min = records[0][3];
    let t_max = records[records.len() - 1][3];
    eprintln!(
        "{out}: {} records, TEC [{}, {}] TECU, t [{}, {}] unix",
        records.len(),
        v_min,
        v_max,
        t_min,
        t_max
    );
    eprintln!(
        "  records {} bytes, sha256 {}",
        text.len(),
        sha256_hex(text.as_bytes())
    );
    match (parse_tsv(&text), parse_series(&text)) {
        (Some(parsed), Some(series)) if parsed == t_records && !series.is_empty() => {
            eprintln!(
                "  roundtrip: {} records parse, identical ({} series)",
                parsed.len(),
                series.len()
            );
        }
        _ => {
            eprintln!("  roundtrip parse void — the TSV stays unverified");
            std::process::exit(1);
        }
    }

    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{NETLOC}/{out_name}");
    if let Some(src) = origin {
        println!("origin {src}");
    }
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(text.as_bytes()));
    println!("format cdaweb_tec");
    println!("ttl {}", TTL_S as u64);
    println!("cmap .");
    println!("lat lat");
    println!("lon lon");
    println!(
        "field cdaweb_tec_tecu cdaweb_tec_tecu inverse-square em TECU {} 0.0 0.0",
        CADENCE_S as u64
    );
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(path) = arg_value(&args, "--probe") {
        probe(&path);
        return;
    }
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => OUT_PATH.to_string(),
    };
    let files = arg_values(&args, "--file");
    let urls = arg_values(&args, "--url");
    if files.is_empty() && urls.is_empty() {
        eprintln!(
            "usage: cdaweb_tec_compiler --probe <cdf> | (--file <cdf> | --url <cdf-url>)... [--out <bin>] [--ci-mode]"
        );
        std::process::exit(2);
    }
    let mut records: Vec<[f64; FIELDS]> = Vec::new();
    for path in &files {
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("{path}: the file stays unread");
            std::process::exit(1);
        };
        collect(&bytes, path, &mut records);
    }
    for url in &urls {
        let Some(bytes) = fetch_raw_bytes(url) else {
            eprintln!("{url}: the CDF stays unfetched");
            std::process::exit(1);
        };
        collect(&bytes, url, &mut records);
    }
    let origin = if files.len() + urls.len() > 1 {
        urls.first()
            .map(|u| u.rsplit_once('/').map(|(dir, _)| dir).unwrap_or(u.as_str()))
    } else {
        urls.first().map(String::as_str)
    };
    finish(records, &out, origin);
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_roundtrip_preserves_records() {
        let records = vec![
            CdawebTecRecord {
                lat: 87.5,
                lon: -180.0,
                tec_tecu: 3.9,
                t_unix: 1_602_633_600.0,
            },
            CdawebTecRecord {
                lat: 85.0,
                lon: -175.0,
                tec_tecu: 12.5,
                t_unix: 1_602_634_500.0,
            },
        ];
        let text = write_tsv(&records).unwrap();
        assert_eq!(parse_tsv(&text), Some(records));
    }

    #[test]
    fn parse_tsv_rejects_foreign_text() {
        assert!(parse_tsv("XXXX").is_none());
        assert!(parse_tsv("TECU").is_none());
    }

    #[test]
    fn parses_cdaweb_tec_when_present() {
        let path = omegaflow::temp_path("tec.cdf");
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(_) => return,
        };
        let file = CdfFile::parse(&bytes).unwrap();
        let tec = file.var("tecUQR").unwrap();
        assert_eq!(tec.dim_sizes, vec![71, 73]);
        assert!(file.var("lat").is_some());
        assert!(file.var("lon").is_some());
        assert!(file.var("Epoch").is_some());
        let records = file.var_records(&bytes, tec).unwrap();
        assert_eq!(records.len(), 96);
        assert_eq!(records[0].1.len(), 71 * 73);
    }
}
