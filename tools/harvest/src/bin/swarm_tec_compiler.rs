use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::swarm_tec::parse_raw;
use omegaflow::cdf::CdfFile;

const NETLOC: &str = "swarm-diss.eo.esa.int";
const COMPILER: &str = "tools/harvest/src/bin/swarm_tec_compiler.rs";
const ANCHOR: &str = "query earth frame=earth_center lat_key=lat lon_key=lon alt_key=r_km alt_unit=km time_key=t_unix datum=earth_center time_scale=UTC";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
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
            var.data_type,
            var.num_elements,
            var.dim_sizes,
            var.dim_vary,
            var.record_vary,
            var.max_rec,
            n_rec,
        );
    }
}

fn emit(bytes: &[u8], label: &str) {
    let Some(records) = parse_raw(bytes) else {
        eprintln!(
            "{label}: raw source carries no measured TEC record — nothing written (0 honored)"
        );
        std::process::exit(1);
    };
    if records.is_empty() {
        eprintln!("{label}: no records — the raw source stays the asset (0 honored)");
        std::process::exit(1);
    }
    let vt_min = records.iter().map(|r| r.vtec).fold(f64::INFINITY, f64::min);
    let vt_max = records
        .iter()
        .map(|r| r.vtec)
        .fold(f64::NEG_INFINITY, f64::max);
    eprintln!(
        "{label}: {} records, VTEC [{}, {}] TECU, t [{}, {}] unix — raw source stays the asset",
        records.len(),
        vt_min,
        vt_max,
        records[0].t_unix,
        records[records.len() - 1].t_unix
    );
    println!("compiler {COMPILER}");
    println!("format swarm_tec");
    println!("{ANCHOR}");
    println!("cmap .");
    println!("lat Latitude");
    println!("lon Longitude");
    println!("field absolute_vtec_tecu absolute_vtec_tecu inverse-square em TECU 86400 0.0 0.0");
}

fn compile_file(path: &str) {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path}: the file stays unread");
        std::process::exit(1);
    };
    emit(&bytes, path);
}

fn compile_url(url: &str) {
    let Some(bytes) = fetch_raw_bytes(url) else {
        eprintln!("{url}: the source stays unfetched");
        std::process::exit(1);
    };
    emit(&bytes, url);
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(path) = arg_value(&args, "--probe") {
        probe(&path);
        return;
    }
    if arg_value(&args, "--out").is_some() || arg_value(&args, "--out-bin").is_some() {
        eprintln!(
            "swarm_tec_compiler: --out refused — raw VirES HAPI JSON or the CDF granule is the asset"
        );
        std::process::exit(2);
    }
    if let Some(url) = arg_value(&args, "--url") {
        compile_url(&url);
    } else if let Some(path) = arg_value(&args, "--file") {
        compile_file(&path);
    } else {
        eprintln!(
            "usage: swarm_tec_compiler --probe <cdf> | --file <cdf|json> | --url <raw> — no compiled derivative is written"
        );
        std::process::exit(2);
    }
    let _ = NETLOC;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hapi_json_parses_measured_rows() {
        let body = br#"{"parameters":[{"name":"Timestamp"},{"name":"Latitude"},{"name":"Longitude"},{"name":"Radius"},{"name":"Absolute_VTEC"}],"data":[["2013-11-25T00:00:00Z",50.0,10.0,6800000.0,12.5],["2013-11-25T00:01:00Z",0.0,0.0,0.0,9.0]]}"#;
        let rows = parse_raw(body).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].lat, 50.0);
        assert_eq!(rows[0].radius_km, 6800.0);
        assert_eq!(rows[0].vtec, 12.5);
    }

    #[test]
    fn the_block_carries_the_measured_orbit_address() {
        let block = format!(
            "url https://example.org/swarm_tec.json\n\
             terms CC-BY-4.0 https://earth.esa.int/eogateway/catalog/swarm-level-2-daily\n\
             ttl 86400\n\
             {ANCHOR}\n\
             field absolute_vtec_tecu absolute_vtec_tecu TECU source_column=5 alt_offset=0.0\n"
        );
        let blocks = omegaflow::archivar::parse_source_blocks(&block).expect("the block parses");
        assert!(matches!(
            &blocks[0].position,
            omegaflow::archivar::SourcePosition::Moving { lat_key, lon_key }
                if lat_key == "lat" && lon_key == "lon"
        ));
        assert_eq!(blocks[0].alt_key.as_deref(), Some("r_km"));
        assert_eq!(blocks[0].time_key.as_deref(), Some("t_unix"));
        assert_eq!(blocks[0].datum.as_deref(), Some("earth_center"));
        omegaflow::archivar::validate_source_blocks(&blocks).expect("the block validates");
    }
}
