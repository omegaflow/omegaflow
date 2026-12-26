use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::geo::parse_ooi_pco2_csv;
use omegaflow::cdn::keep_local;
use omegaflow::sha256::sha256_hex;

const NETLOC: &str = "erddap.dataexplorer.oceanobservatories.org";
const DEFAULT_URL: &str = "https://erddap.dataexplorer.oceanobservatories.org/erddap/tabledap/ooi-ga01sumo-sbd12-04-pco2aa000.csv?time,sea_surface_temperature,surface_partial_pressure_of_carbon_dioxide_in_sea_water";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn selftest() {
    let csv = b"time,sea_surface_temperature,surface_partial_pressure_of_carbon_dioxide_in_sea_water\nUTC,degree_Celsius,uatm\n2024-01-01T00:00:00Z,10.5,410.2\n2024-01-01T01:00:00Z,,411.0\n";
    let recs = parse_ooi_pco2_csv(csv).unwrap();
    assert_eq!(recs.len(), 3, "two pCO2 samples and one SST sample");
    assert_eq!(recs[0].comp, 0);
    assert_eq!(recs[0].val, 410.2);
    assert_eq!(recs[1].comp, 1);
    assert_eq!(recs[1].val, 10.5);
    assert_eq!(recs[2].comp, 0);
    assert_eq!(recs[2].val, 411.0);
    println!("ooi_pco2_compiler selftest: 3 samples, missing temperature skipped");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--selftest") {
        selftest();
        return;
    }
    omegaflow::archivar::cdn::require_ci();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let url = match arg_value(&args, "--url") {
        Some(u) => u,
        None => DEFAULT_URL.to_string(),
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => "ooi_pco2.csv".to_string(),
    };
    let Some(body) = fetch_raw_bytes(&url) else {
        eprintln!("ooi_pco2_compiler: fetch void ({url})");
        std::process::exit(1);
    };
    let Some(records) = parse_ooi_pco2_csv(&body) else {
        eprintln!(
            "ooi_pco2_compiler: the table carries no pCO2 sample — the CSV stays unwritten (0 honored)"
        );
        std::process::exit(1);
    };
    if let Err(e) = std::fs::write(&out, &body) {
        eprintln!("ooi_pco2_compiler: write {out}: {e}");
        std::process::exit(1);
    }
    eprintln!(
        "ooi_pco2_compiler: {} samples, {} raw CSV bytes, sha256 {}",
        records.len(),
        body.len(),
        sha256_hex(&body)
    );
    if ci_mode {
        keep_local(NETLOC, &out);
    }
}
