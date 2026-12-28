use omegaflow::archivar::asset_path::compiled;
use omegaflow::sk_atm_bins;
use omegaflow_harvest::table::{arg_value, has_flag, load_source};

const NETLOC: &str = "zenodo.org";
const FORMAT: &str = "sk_atm_bins";
const COMPILER: &str = "tools/harvest/src/bin/sk_atm_bins_compiler.rs";
const DEFAULT_URL: &str = "https://zenodo.org/api/records/8401262/files/sk_atm_2023.tar.gz/content";
const DEFAULT_OUT: &str = "sk_atm_bins.tar.gz";

fn selftest() {
    let bins = "# SampleName LogP_lo LogP_hi CosZ_lo CosZ_hi\nsk1-3_fc_subgev_1ring_elike 2.00 2.40 -1.00 -0.84\n";
    let data = "# Counts\n185.0\n";
    let Some(table) = sk_atm_bins::parse_bins(bins, data) else {
        eprintln!("selftest: the fixture parses void");
        std::process::exit(1);
    };
    if table.rows.len() != 1 || table.rows[0][5] != Some(185.0) {
        eprintln!("selftest: the fixture does not carry edges/counts");
        std::process::exit(1);
    }
    eprintln!("sk_atm_bins_compiler: selftest passes (raw text pairing)");
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if has_flag(&args, "--selftest") {
        selftest();
        return;
    }
    let Some((src, bytes)) = load_source(&args, DEFAULT_URL) else {
        std::process::exit(1);
    };
    let Some(table) = sk_atm_bins::parse_tar_gz(&bytes) else {
        eprintln!("{src}: no complete bin pair survived — absent (0 honored)");
        std::process::exit(1);
    };
    if has_flag(&args, "--stat") {
        eprintln!("{src}: {} data row(s)", table.rows.len());
        return;
    }
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            let path = compiled(NETLOC, DEFAULT_OUT);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            path.to_string_lossy().into_owned()
        }
    };
    if let Some(parent) = std::path::Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out, &bytes).is_err() {
        eprintln!("{out}: write returned void");
        std::process::exit(1);
    }
    let out_name = match std::path::Path::new(&out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.clone(),
    };
    println!("url local/{NETLOC}/{out_name}");
    println!("origin {src}");
    println!("compiler {COMPILER}");
    println!("sha256 {}", omegaflow::archivar::sha256::sha256_hex(&bytes));
    println!("format {FORMAT}");
    eprintln!(
        "{out}: {} rows, raw tar.gz ({} B)",
        table.rows.len(),
        bytes.len()
    );
    if has_flag(&args, "--ci-mode") && !omegaflow::cdn::keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BINS: &str = "# SampleName LogP_lo LogP_hi CosZ_lo CosZ_hi\nsk1-3_fc_subgev_1ring_elike 2.00 2.40 -1.00 -0.84\n";
    const DATA: &str = "# Counts\n185.0\n";

    #[test]
    fn bins_and_counts_pair_in_order() {
        let table = sk_atm_bins::parse_bins(BINS, DATA).expect("raw tables pair");
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0][5], Some(185.0));
    }

    #[test]
    fn missing_or_extra_count_refuses_the_asset() {
        assert!(sk_atm_bins::parse_bins(BINS, "# Counts\n").is_none());
    }
}
