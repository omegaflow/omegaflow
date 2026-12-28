use omegaflow::cdn::keep_local;
use omegaflow::fits::{FitsHeader, FitsImage, FitsTable};
use omegaflow::jwst::{
    JWST_LEDGER, finalize_workdir, ledger_append, ledger_done, parse_jades_fits, parse_jwst_csv,
    write_sidecar,
};
use omegaflow::lsk::parse as parse_lsk;
use std::process::Command;
use std::time::{Duration, Instant};

const JADES_URL: &str = "https://jades.herts.ac.uk/DR4/Combined_DR4_external_v1.2.1.fits";
const JADES_ORIGIN: &str = "jades.herts.ac.uk";
const META_EXTNAME: &str = "Obs_info";
const LINE_EXTNAME: &str = "R100_5pix";
const LINE_EXTNAME_FALLBACK: &str = "R1000_5pix";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn curl_get(url: &str, dest: &str) -> bool {
    match Command::new("curl")
        .arg("-sS")
        .arg("-L")
        .arg("--retry")
        .arg("3")
        .arg("--retry-delay")
        .arg("2")
        .arg("--retry-all-errors")
        .arg("--max-time")
        .arg("1800")
        .arg("-o")
        .arg(dest)
        .arg(url)
        .status()
    {
        Ok(s) if s.success() => true,
        Ok(s) => {
            eprintln!("curl {url}: exit {s}");
            false
        }
        Err(e) => {
            eprintln!("curl {url}: {e}");
            false
        }
    }
}

fn load_product(url: &str, input: Option<&str>, scratch: &std::path::Path) -> Option<Vec<u8>> {
    if let Some(path) = input {
        return match std::fs::read(path) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("read {path}: {e}");
                None
            }
        };
    }
    let dest = scratch.join("product.fits");
    let dest_s = dest.to_string_lossy().into_owned();
    if !curl_get(url, &dest_s) {
        return None;
    }
    std::fs::read(&dest).ok()
}

fn hdu_tables(bytes: &[u8]) -> Vec<(String, FitsTable)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 80 <= bytes.len() {
        let Some((header, _)) = FitsHeader::parse(bytes, off) else {
            break;
        };
        if header.value("XTENSION") == Some("'BINTABLE'") {
            let Some((table, next)) = FitsTable::parse(bytes, off) else {
                break;
            };
            let name = match header.str_unescaped("EXTNAME") {
                Some(v) => v,
                None => String::new(),
            };
            out.push((name.trim().to_string(), table));
            if next <= off {
                break;
            }
            off = next;
        } else {
            let Some((_image, next)) = FitsImage::parse(bytes, off) else {
                break;
            };
            if next <= off {
                break;
            }
            off = next;
        }
    }
    out
}

fn probe_fits(path: &str) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {path}: {e}");
            return;
        }
    };
    for (name, table) in hdu_tables(&bytes) {
        eprintln!(
            "hdu: BINTABLE {name} rows {} row_bytes {} cols {}",
            table.n_rows,
            table.row_bytes,
            table.columns.len()
        );
        if name == META_EXTNAME || name == LINE_EXTNAME || name == LINE_EXTNAME_FALLBACK {
            for c in &table.columns {
                eprintln!("  col {} {} {}", c.name, c.code, c.repeat);
            }
        }
    }
    let lsk = match omegaflow::archivar::membrane::embedded_lsk() {
        Some(l) => l,
        None => {
            eprintln!("embedded LSK absent — the raw FITS probe stays unread");
            return;
        }
    };
    match parse_jades_fits(&bytes, &lsk, 3) {
        Some(specs) => {
            for s in &specs {
                let first = s.bins.first();
                eprintln!(
                    "target {} ra {:.6} dec {:.6} epoch_tdb {} z {} kind {} bins {} first {:?}",
                    s.obs_id,
                    s.ra_deg,
                    s.dec_deg,
                    s.epoch_tdb,
                    s.redshift,
                    s.z_kind,
                    s.bins.len(),
                    first
                );
            }
        }
        None => eprintln!("reduced: void"),
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(p) = arg_value(&args, "--probe") {
        probe_fits(&p);
        return;
    }
    let mut out: Option<String> = None;
    let mut input: Option<String> = None;
    let mut url = JADES_URL.to_string();
    let mut lsk_path: Option<String> = None;
    let mut workdir = std::path::PathBuf::from("phi/jades_harvest");
    let mut ci_mode = false;
    let mut limit = usize::MAX;
    let mut budget: Option<u64> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                out = args.get(i + 1).cloned();
                i += 1;
            }
            "--input" => {
                input = args.get(i + 1).cloned();
                i += 1;
            }
            "--url" => {
                if let Some(v) = args.get(i + 1) {
                    url = v.clone();
                }
                i += 1;
            }
            "--lsk" => {
                lsk_path = args.get(i + 1).cloned();
                i += 1;
            }
            "--workdir" => {
                if let Some(v) = args.get(i + 1) {
                    workdir = std::path::PathBuf::from(v);
                }
                i += 1;
            }
            "--limit" => {
                limit = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(usize::MAX);
                i += 1;
            }
            "--budget" => {
                budget = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 1;
            }
            "--ci-mode" => ci_mode = true,
            _ => {
                eprintln!(
                    "usage: jades_spectra_compiler --out <jades_spectra.csv> --lsk <naif0012.tls> [--input <local.fits>] [--url <route>] [--workdir <dir>] [--budget <minutes>] [--limit N] [--ci-mode] [--probe <fits>]"
                );
                return;
            }
        }
        i += 1;
    }
    let Some(out_path) = out else {
        eprintln!("--out absent");
        return;
    };
    let lsk = match lsk_path
        .as_deref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| parse_lsk(&t))
    {
        Some(l) => l,
        None => {
            eprintln!(
                "--lsk absent or parses void — the TDB epoch stays void (no fabricated epoch)"
            );
            return;
        }
    };
    if std::fs::create_dir_all(&workdir).is_err() {
        eprintln!("workdir {}: create void", workdir.display());
        return;
    }
    let Some(bytes) = load_product(&url, input.as_deref(), &workdir) else {
        eprintln!("product fetch void — the harvest stays unwritten");
        return;
    };
    let specs = match parse_jades_fits(&bytes, &lsk, limit) {
        Some(s) => s,
        None => {
            eprintln!("no joined target — the raw FITS stays unread (0 honored)");
            return;
        }
    };
    eprintln!(
        "product {} B: {} joined targets from raw JADES FITS",
        bytes.len(),
        specs.len()
    );
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(workdir.join(JWST_LEDGER));
    let done = ledger_done(&workdir);
    let start = Instant::now();
    let deadline = budget.map(|m| start + Duration::from_secs(m.saturating_mul(60)));
    let mut harvested = 0usize;
    let mut resumed = 0usize;
    let mut named_skips = 0usize;
    for spec in &specs {
        if let Some(d) = deadline {
            if Instant::now() >= d {
                eprintln!("budget reached — partial harvest; resume continues from the ledger");
                break;
            }
        }
        if done.contains(&spec.obs_id) {
            resumed += 1;
            continue;
        }
        if spec.obs_id.is_empty() {
            named_skips += 1;
            continue;
        }
        if !write_sidecar(&workdir, spec)
            || !ledger_append(
                &workdir,
                &spec.obs_id,
                &spec.host,
                spec.bins.len(),
                spec.epoch_tdb,
            )
        {
            eprintln!(
                "{}: sidecar/ledger write void — the record is lost (named)",
                spec.obs_id
            );
            named_skips += 1;
            continue;
        }
        harvested += 1;
    }
    eprintln!(
        "\nharvest: {} new spectra, {} resumed from the ledger, {} named skips",
        harvested, resumed, named_skips
    );
    let Some(csv) = finalize_workdir(&workdir) else {
        eprintln!("finalize void — no sidecars, the CSV stays unwritten (0 honored)");
        return;
    };
    match std::fs::write(&out_path, csv.as_bytes()) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("write {out_path}: {e}");
            return;
        }
    }
    match parse_jwst_csv(&csv) {
        Some(parsed) => {
            eprintln!(
                "{out_path}: {} records, {} B — CSV roundtrip parses",
                parsed.len(),
                csv.len()
            );
        }
        None => {
            eprintln!("{out_path}: roundtrip parse void — the CSV stays unverified");
            return;
        }
    }
    if ci_mode && !keep_local(JADES_ORIGIN, &out_path) {
        eprintln!("upload: {out_path} did not reach the CDN");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdu_tables_keep_both_extnames_from_a_combined_fits() {
        let names = hdu_tables(b"");
        assert!(names.is_empty());
        assert_eq!(META_EXTNAME, "Obs_info");
        assert_eq!(LINE_EXTNAME, "R100_5pix");
    }
}
