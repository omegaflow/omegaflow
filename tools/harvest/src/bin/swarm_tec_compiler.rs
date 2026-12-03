use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdf::{CdfFile, value_present};
use omegaflow::cdn::upload_release;
use omegaflow::inflate::zip_members;
use std::collections::HashMap;

const MAGIC: &[u8; 4] = b"SCTE";
const FIELDS: usize = 5;
const NETLOC: &str = "swarm-diss.eo.esa.int";
const DEFAULT_OUT: &str = "swarm_tec.bin";
const COMPILER: &str = "tools/harvest/src/bin/swarm_tec_compiler.rs";
const ANCHOR: &str = "query earth frame=earth_center lat_key=lat lon_key=lon alt_key=r_km alt_unit=km time_key=t_unix datum=earth_center time_scale=UTC";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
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
            "  var {} {} {} x{} dims {:?} vary {:?} record_vary {} max_rec {} records {:?}",
            var.var_num,
            var.name,
            type_name(var.data_type),
            var.num_elements,
            var.dim_sizes,
            var.dim_vary,
            var.record_vary,
            var.max_rec,
            n_rec,
        );
        match file.var_records(&bytes, var) {
            Ok(records) => {
                if let Some((rec, vals)) = records.first() {
                    let real: Vec<f64> = vals
                        .iter()
                        .copied()
                        .filter(|v| value_present(*v))
                        .take(4)
                        .collect();
                    eprintln!(
                        "    rec {rec} n {} real-first {:?} fill {:?}",
                        vals.len(),
                        real,
                        vals.first().copied()
                    );
                }
            }
            Err(note) => eprintln!("    records: {:?}", note),
        }
    }
}

fn scalar_map(file: &CdfFile, bytes: &[u8], name: &str) -> Option<HashMap<u32, f64>> {
    let var = file.var(name)?;
    let records = file.var_records(bytes, var).ok()?;
    let mut map = HashMap::with_capacity(records.len());
    for (rec, vals) in records {
        if let Some(v) = vals.first().copied() {
            map.insert(rec, v);
        }
    }
    Some(map)
}

fn write_bin(records: &[[f64; FIELDS]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + records.len() * FIELDS * 8);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for r in records {
        for v in r {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

fn parse_bin(bytes: &[u8]) -> Option<Vec<[f64; FIELDS]>> {
    if bytes.get(0..4)? != MAGIC {
        return None;
    }
    let n = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if bytes.len() != 8 + n * FIELDS * 8 {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let mut r = [0.0f64; FIELDS];
        for (j, slot) in r.iter_mut().enumerate() {
            let off = 8 + i * FIELDS * 8 + j * 8;
            *slot = f64::from_le_bytes(bytes.get(off..off + 8)?.try_into().ok()?);
        }
        out.push(r);
    }
    Some(out)
}

fn emit(bytes: &[u8], out: &str, source: Option<&str>) {
    let label = source.unwrap_or(out);
    let file = match CdfFile::parse(bytes) {
        Ok(f) => f,
        Err(note) => {
            eprintln!("{label}: {:?}", note);
            std::process::exit(1);
        }
    };
    let Some(epoch_var) = file.var("Timestamp") else {
        eprintln!("Timestamp absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let epoch = match file.epoch_map(bytes, epoch_var) {
        Ok(m) => m,
        Err(note) => {
            eprintln!("Timestamp: {:?}", note);
            std::process::exit(1);
        }
    };
    let Some(lat) = scalar_map(&file, bytes, "Latitude") else {
        eprintln!("Latitude absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let Some(lon) = scalar_map(&file, bytes, "Longitude") else {
        eprintln!("Longitude absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let Some(radius) = scalar_map(&file, bytes, "Radius") else {
        eprintln!("Radius absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };
    let Some(vtec) = scalar_map(&file, bytes, "Absolute_VTEC") else {
        eprintln!("Absolute_VTEC absent — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    };

    let mut records: Vec<[f64; FIELDS]> = Vec::with_capacity(epoch.len());
    let mut skipped = 0usize;
    for (rec, t) in &epoch {
        let (Some(&la), Some(&lo), Some(&ra), Some(&vt)) =
            (lat.get(rec), lon.get(rec), radius.get(rec), vtec.get(rec))
        else {
            skipped += 1;
            continue;
        };
        let radius_km = ra / 1000.0;
        let all_present = value_present(*t)
            && value_present(la)
            && value_present(lo)
            && value_present(radius_km)
            && value_present(vt);
        if !all_present || radius_km <= 0.0 {
            skipped += 1;
            continue;
        }
        records.push([la, lo, radius_km, *t, vt]);
    }
    records.sort_by(|a, b| {
        a[3].total_cmp(&b[3])
            .then(a[0].total_cmp(&b[0]))
            .then(a[1].total_cmp(&b[1]))
            .then(a[2].total_cmp(&b[2]))
            .then(a[4].total_cmp(&b[4]))
    });

    if records.is_empty() {
        eprintln!("no records — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let bytes_out = write_bin(&records);
    if std::fs::write(out, &bytes_out).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    let vt_min = records.iter().map(|r| r[4]).fold(f64::INFINITY, f64::min);
    let vt_max = records
        .iter()
        .map(|r| r[4])
        .fold(f64::NEG_INFINITY, f64::max);
    let t_min = records.first().map(|r| r[3]);
    let t_max = records.last().map(|r| r[3]);
    let t_range = match (t_min, t_max) {
        (Some(a), Some(b)) => format!("{a}, {b}"),
        _ => String::from("absent"),
    };
    eprintln!(
        "{out}: {} records ({} skipped), VTEC [{}, {}] TECU, t [{}] unix",
        records.len(),
        skipped,
        vt_min,
        vt_max,
        t_range
    );
    eprintln!(
        "  records {} bytes, sha256 {}",
        bytes_out.len(),
        sha256_hex(&bytes_out)
    );
    match parse_bin(&bytes_out) {
        Some(parsed) if parsed == records => {
            eprintln!("  roundtrip: {} records parse, identical", parsed.len());
        }
        Some(parsed) => {
            eprintln!(
                "  roundtrip: {} records parse but differ from the emitted set",
                parsed.len()
            );
            std::process::exit(1);
        }
        None => {
            eprintln!("  roundtrip parse void — the bin stays unverified");
            std::process::exit(1);
        }
    }

    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url https://github.com/omegaflow/sources/releases/download/{NETLOC}/{out_name}");
    if let Some(src) = source {
        println!("origin {src}");
    }
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(&bytes_out));
    println!("format swarm_tec");
    println!("ttl 86400");
    println!("{ANCHOR}");
    println!("cmap .");
    println!("lat Latitude");
    println!("lon Longitude");
    println!("field absolute_vtec_tecu absolute_vtec_tecu inverse-square em TECU 86400 0.0 0.0");
}

fn compile_file(path: &str, out: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    emit(&bytes, out, None);
}

fn compile_url(url: &str, out: &str) {
    let Some(zip) = fetch_raw_bytes(url) else {
        eprintln!("{url}: the zip stays unfetched");
        std::process::exit(1);
    };
    let mut cdf: Option<Vec<u8>> = None;
    let members = zip_members(&zip, |name, data| {
        if cdf.is_none() && name.to_ascii_lowercase().ends_with(".cdf") {
            cdf = Some(data.to_vec());
        }
    });
    let Some(cdf) = cdf else {
        match members {
            Some(n) => eprintln!(
                "{url}: no cdf member among {n} zip members — the bin stays unwritten (0 honored)"
            ),
            None => eprintln!(
                "{url}: no cdf member; the member count is void — the bin stays unwritten (0 honored)"
            ),
        }
        std::process::exit(1);
    };
    emit(&cdf, out, Some(url));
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
        None => DEFAULT_OUT.to_string(),
    };
    if let Some(url) = arg_value(&args, "--url") {
        compile_url(&url, &out);
    } else if let Some(path) = arg_value(&args, "--file") {
        compile_file(&path, &out);
    } else {
        eprintln!(
            "usage: swarm_tec_compiler --probe <cdf> | --file <cdf> | --url <zip> [--out <bin>] [--ci-mode]"
        );
        std::process::exit(2);
    }
    if ci_mode && !upload_release(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bin_roundtrip_preserves_records() {
        let records = vec![
            [50.0, 10.0, 6800.0, 1_700_000_000.0, 12.5],
            [-30.0, 200.0, 6900.0, 1_700_000_060.0, 3.25],
        ];
        let bytes = write_bin(&records);
        assert_eq!(bytes.len(), 8 + records.len() * FIELDS * 8);
        assert_eq!(parse_bin(&bytes).as_deref(), Some(records.as_slice()));
    }

    #[test]
    fn parse_bin_rejects_foreign_magic_and_short_body() {
        assert!(parse_bin(b"SCTE").is_none());
        assert!(parse_bin(b"XXXX").is_none());
        let good = write_bin(&[[0.0; FIELDS]]);
        let short = good[..good.len() - 1].to_vec();
        assert!(parse_bin(&short).is_none());
    }

    #[test]
    fn the_block_carries_the_measured_orbit_address() {
        let block = format!(
            "url https://example.org/swarm_tec.bin\n\
             terms CC-BY-4.0 https://earth.esa.int/eogateway/catalog/swarm-level-2-daily\n\
             ttl 86400\n\
             {ANCHOR}\n\
             field absolute_vtec_tecu absolute_vtec_tecu TECU source_column=5 alt_offset=0.0\n"
        );
        let blocks =
            omegaflow::archivar::parse_source_blocks(&block).expect("the block parses");
        assert!(matches!(
            &blocks[0].position,
            omegaflow::archivar::SourcePosition::Moving { lat_key, lon_key }
                if lat_key == "lat" && lon_key == "lon"
        ));
        assert_eq!(blocks[0].alt_key.as_deref(), Some("r_km"));
        assert_eq!(blocks[0].time_key.as_deref(), Some("t_unix"));
        assert_eq!(blocks[0].datum.as_deref(), Some("earth_center"));
        omegaflow::archivar::validate_source_blocks(&blocks)
            .expect("the block validates");
    }
}
