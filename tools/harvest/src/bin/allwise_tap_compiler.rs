use omegaflow::archivar::{allwise, uws};
use omegaflow::cdn::keep_local;

const NETLOC: &str = "irsa.ipac.caltech.edu";
const DEFAULT_ASYNC_BASE: &str = "https://irsa.ipac.caltech.edu/TAP/async";
const SRC_QUERY: &str = "SELECT ra,dec,w1mpro,w2mpro,w3mpro,w4mpro,w3snr,w4snr FROM allsky_4band_p3as_psd WHERE w1mpro IS NOT NULL";
const DEFAULT_OUT: &str = "sources/irsa.ipac.caltech.edu/allwise_psd.vot";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fetch_result(args: &[String], poll_secs: u64) -> Option<String> {
    match arg_value(args, "--job") {
        Some(job) => {
            eprintln!("uws job: {job}");
            match uws::uws_poll(&job, uws::UWS_POLL_STEP_S, poll_secs, &[]) {
                Some(phase) if phase == "COMPLETED" => {}
                Some(phase) => {
                    eprintln!("uws job phase {phase} — the query stays unharvested");
                    return None;
                }
                None => return None,
            }
            match uws::uws_result_bytes(&job, &[]) {
                Some(bytes) => String::from_utf8(bytes).ok(),
                None => {
                    eprintln!("uws result void at {job} — the query stays unharvested");
                    None
                }
            }
        }
        None => {
            let async_base = match arg_value(args, "--async-base") {
                Some(v) => v,
                None => DEFAULT_ASYNC_BASE.to_string(),
            };
            let query = match arg_value(args, "--query") {
                Some(v) => v,
                None => SRC_QUERY.to_string(),
            };
            let params = [
                ("REQUEST", "doQuery"),
                ("LANG", "ADQL"),
                ("FORMAT", "votable/td"),
                ("QUERY", query.as_str()),
            ];
            let job = match uws::uws_submit(&async_base, &params, &[]) {
                Some(j) => j,
                None => {
                    eprintln!("uws submit void at {async_base} — the query stays unharvested");
                    return None;
                }
            };
            eprintln!("uws job: {job}");
            if uws::uws_phase(&job, &[]).as_deref() == Some("PENDING")
                && !uws::uws_post_phase(&job, "RUN", &[])
            {
                eprintln!("uws run post void at {job}/phase — the job may stay PENDING");
            }
            let body = match uws::uws_poll(&job, uws::UWS_POLL_STEP_S, poll_secs, &[]) {
                Some(phase) if phase == "COMPLETED" => match uws::uws_result_bytes(&job, &[]) {
                    Some(bytes) => String::from_utf8(bytes).ok(),
                    None => {
                        eprintln!("uws result void at {job} — the query stays unharvested");
                        None
                    }
                },
                Some(phase) => {
                    eprintln!("uws job phase {phase} — the query stays unharvested");
                    None
                }
                None => None,
            };
            if !uws::uws_delete(&job, &[]) {
                eprintln!("uws delete void at {job} — the job expires on the service");
            }
            body
        }
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out_path = match arg_value(&args, "--out") {
        Some(v) => v,
        None => DEFAULT_OUT.to_string(),
    };
    if let Some(parent) = std::path::Path::new(&out_path).parent()
        && !parent.as_os_str().is_empty()
        && std::fs::create_dir_all(parent).is_err()
    {
        eprintln!("allwise_tap_compiler: create parent dir of {out_path} void");
        std::process::exit(1);
    }
    let poll_secs = match arg_value(&args, "--poll") {
        Some(s) => match s.parse::<u64>() {
            Ok(v) if v > 0 => v,
            _ => {
                eprintln!("allwise_tap_compiler: --poll {s} is no positive count — refused");
                std::process::exit(1);
            }
        },
        None => uws::UWS_POLL_BUDGET_S,
    };
    let body = match arg_value(&args, "--input") {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("allwise_tap_compiler: read {path}: {e}");
                std::process::exit(1);
            }
        },
        None => match fetch_result(&args, poll_secs) {
            Some(b) => b,
            None => std::process::exit(1),
        },
    };
    if body.is_empty() {
        eprintln!(
            "allwise_tap_compiler: the result body is void — the VOTable stays unwritten (0 honored)"
        );
        std::process::exit(1);
    }
    let sources = match allwise::parse_votable(&body) {
        Some(s) => s,
        None => {
            eprintln!(
                "allwise votable: {} B carry no measured row — the VOTable stays unwritten (0 honored)",
                body.len()
            );
            std::process::exit(1);
        }
    };
    if std::fs::write(&out_path, body.as_bytes()).is_err() {
        eprintln!("allwise_tap_compiler: write {out_path} void");
        std::process::exit(1);
    }
    let reparsed = std::fs::read_to_string(&out_path)
        .ok()
        .and_then(|text| allwise::parse_votable(&text));
    match reparsed {
        Some(parsed) if parsed.len() == sources.len() => {
            eprintln!(
                "allwise psd: {} rows, {} B -> {out_path} (raw VOTable verified)",
                parsed.len(),
                body.len()
            );
        }
        _ => {
            eprintln!(
                "allwise_tap_compiler: {out_path}: raw VOTable parse void — the asset stays unverified"
            );
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local(NETLOC, &out_path) {
        eprintln!("allwise_tap_compiler: upload {out_path} did not reach the CDN");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEASURED_VOTABLE: &str = r#"<VOTABLE version="1.3"><RESOURCE><TABLE>
<FIELD name="ra" datatype="double"/><FIELD name="dec" datatype="double"/>
<FIELD name="w1mpro" datatype="float"/><FIELD name="w2mpro" datatype="float"/>
<FIELD name="w3mpro" datatype="float"/><FIELD name="w4mpro" datatype="float"/>
<FIELD name="w3snr" datatype="float"/><FIELD name="w4snr" datatype="float"/>
<DATA><TABLEDATA><TR><TD>189.5907715</TD><TD>-50.3575314</TD>
<TD>13.615</TD><TD>13.666</TD><TD>12.826</TD><TD>9.617</TD>
<TD>0.7</TD><TD>0.0</TD></TR></TABLEDATA></DATA>
</TABLE></RESOURCE></VOTABLE>"#;

    #[test]
    fn raw_votable_carries_the_measured_row() {
        let recs = allwise::parse_votable(MEASURED_VOTABLE).expect("the measured VOTable parses");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].ra, 189.5907715);
        assert_eq!(recs[0].dec, -50.3575314);
        assert_eq!(recs[0].w1mpro, Some(13.615));
        assert_eq!(recs[0].w4snr, Some(0.0));
    }

    #[test]
    fn raw_votable_without_rows_is_refused() {
        assert!(allwise::parse_votable("<VOTABLE><RESOURCE/></VOTABLE>").is_none());
        assert!(allwise::parse_votable("").is_none());
    }
}
