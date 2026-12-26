use omegaflow::archivar::embedded_lsk;
use omegaflow::cdn::keep_local;
use omegaflow::gaia_sso::{
    GAIA_SSO_TABLE, GAIA_TAP_SYNC, GaiaBody, parse_observation_csv, tno_table,
};
use std::process::Command;
const CDN_RELEASE: &str = "gea.esac.esa.int";
const DEFAULT_OUT: &str = "sources/gea.esac.esa.int/gaia_sso_tno.csv";

const SELECT_COLUMNS: &str = "number_mp, epoch_utc, ra, dec, ra_error_random, dec_error_random, ra_error_systematic, dec_error_systematic";

pub fn observation_adql(number_mp: u32) -> String {
    format!("SELECT {SELECT_COLUMNS} FROM {GAIA_SSO_TABLE} WHERE number_mp = {number_mp}")
}

fn tap_csv(adql: &str) -> Option<(String, Vec<u8>)> {
    let out = Command::new("curl")
        .arg("-sS")
        .arg("-m")
        .arg("180")
        .arg("-A")
        .arg("omegaflow-gaia-sso-compiler/1.0")
        .arg("-G")
        .arg(GAIA_TAP_SYNC)
        .arg("--data-urlencode")
        .arg("REQUEST=doQuery")
        .arg("--data-urlencode")
        .arg("LANG=ADQL")
        .arg("--data-urlencode")
        .arg("FORMAT=csv")
        .arg("--data-urlencode")
        .arg(format!("QUERY={adql}"))
        .arg("-o")
        .arg("-")
        .arg("-w")
        .arg("\n%{http_code}")
        .output()
        .ok()?;
    let stdout = out.stdout;
    let idx = stdout.iter().rposition(|&b| b == b'\n')?;
    let code = String::from_utf8_lossy(&stdout[idx + 1..])
        .trim()
        .to_string();
    Some((code, stdout[..idx].to_vec()))
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().collect();
    let mut out_path = DEFAULT_OUT.to_string();
    let mut ci_mode = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                out_path = match args.get(i + 1) {
                    Some(p) => p.clone(),
                    None => {
                        eprintln!("--out needs a path");
                        std::process::exit(1);
                    }
                };
                i += 1;
            }
            "--ci-mode" => ci_mode = true,
            "--help" | "-h" => {
                println!("usage: gaia_sso_compiler [--out <gaia_sso_tno.csv>] [--ci-mode]");
                return;
            }
            _ => {}
        }
        i += 1;
    }
    let Some(lsk) = embedded_lsk() else {
        eprintln!(
            "gaia_sso: the embedded leap-second table reads void — the transit epochs stay unconverted"
        );
        std::process::exit(1);
    };
    let mut header: Option<String> = None;
    let mut raw_rows = String::new();
    let mut total_rows = 0usize;
    let mut total_emitted = 0usize;
    for (name, number_mp) in tno_table() {
        let adql = observation_adql(number_mp);
        let Some((code, body)) = tap_csv(&adql) else {
            println!(
                "gaia_sso {name} ({number_mp}): the TAP query did not answer (measured stall) — the harvest stays pending"
            );
            std::process::exit(1);
        };
        if code != "200" {
            println!(
                "gaia_sso {name} ({number_mp}): the TAP endpoint answered HTTP {code} — the harvest stays pending"
            );
            std::process::exit(1);
        }
        let text = match std::str::from_utf8(&body) {
            Ok(t) => t,
            Err(_) => {
                println!(
                    "gaia_sso {name} ({number_mp}): the HTTP 200 body is not UTF-8 — the harvest stays pending"
                );
                std::process::exit(1);
            }
        };
        match parse_observation_csv(text, &lsk) {
            Some((bodies, counts)) => {
                println!(
                    "gaia_sso {name}: rows {} emitted {} (epoch_void {} position_void {} sigma_void {})",
                    counts.rows,
                    counts.emitted,
                    counts.epoch_void,
                    counts.position_void,
                    counts.sigma_void
                );
                total_rows += counts.rows;
                total_emitted += counts.emitted;
                let _: Vec<GaiaBody> = bodies;
                let mut lines = text.lines();
                if let Some(h) = lines.next() {
                    if header.is_none() {
                        header = Some(h.to_string());
                    }
                }
                for line in lines {
                    if line.trim().is_empty() {
                        continue;
                    }
                    raw_rows.push_str(line);
                    raw_rows.push('\n');
                }
            }
            None => {
                println!(
                    "gaia_sso {name} ({number_mp}): the HTTP 200 CSV did not parse to measured transits (schema absent or rows void) — the harvest stays pending"
                );
                std::process::exit(1);
            }
        }
    }
    let Some(header) = header else {
        eprintln!("gaia_sso: no CSV header was measured — the asset stays unwritten");
        std::process::exit(1);
    };
    let combined = format!("{header}\n{raw_rows}");
    let parsed = match parse_observation_csv(&combined, &lsk) {
        Some((bodies, counts)) if counts.emitted == total_emitted && !bodies.is_empty() => bodies,
        _ => {
            eprintln!(
                "gaia_sso: the combined raw CSV does not roundtrip to the measured transits — the asset stays unverified"
            );
            std::process::exit(1);
        }
    };
    println!(
        "gaia_sso: bodies {} | rows {total_rows} | emitted {total_emitted}",
        parsed.len()
    );
    if let Some(parent) = std::path::Path::new(&out_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&out_path, combined.as_bytes()).is_err() {
        eprintln!("gaia_sso: write {} returned void", out_path);
        std::process::exit(1);
    }
    let transits: usize = parsed.iter().map(|b| b.transits.len()).sum();
    println!(
        "gaia_sso: {} B -> {} ({} bodies, {transits} transits, raw CSV verified)",
        combined.len(),
        out_path,
        parsed.len()
    );
    if ci_mode && !keep_local(CDN_RELEASE, &out_path) {
        eprintln!("gaia_sso: {} did not reach the CDN", out_path);
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observation_adql_selects_the_measured_columns_for_one_number() {
        let q = observation_adql(50000);
        assert!(q.starts_with(&format!(
            "SELECT {SELECT_COLUMNS} FROM {GAIA_SSO_TABLE} WHERE number_mp = 50000"
        )));
        assert!(q.contains("ra_error_random"));
        assert!(q.contains("dec_error_systematic"));
        assert!(!q.contains("g_mag"));
    }

    #[test]
    fn table_covers_fourteen_bright_bodies() {
        assert_eq!(tno_table().len(), 14);
    }
}
