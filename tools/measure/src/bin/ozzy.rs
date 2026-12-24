use std::collections::BTreeSet;
use std::env;
use std::process::exit;

use omegaflow::mathematikerin::ozzy::{
    NegativeIndexState, NetworkNullWait, directed_transitivity, negative_index_nodes,
    network_null_required_surrogates, network_null_test,
};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn usage() {
    eprintln!(
        "ozzy — the negative fuzzy index, descriptive network transitivity and the network null:\n\
         \x20 ozzy --matrix <tsv>                     read the field_te_query matrix artifact (driver, target, state, pass, te, p)\n\
         \x20 ozzy --observed <v> --null <file> --alpha <q> --family <n>\n\
         \x20                                        test one network statistic against a measured surrogate ensemble\n\
         The family floor is B >= ceil(family / alpha) (B >= 1/alpha for one cell).\n\
         Transitivity is a descriptive network metric, never a causal rule.\n\
         A negative-index candidate is a candidate, not proof."
    );
}

fn read_matrix(path: &str) -> Result<(Vec<String>, Vec<(String, String, bool, bool)>), String> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| format!("the matrix artifact at {path} is not readable"))?;
    let mut nodes: BTreeSet<String> = BTreeSet::new();
    let mut cells = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("driver\t") {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 6 {
            return Err(format!(
                "matrix line carries {} field(s), expected driver, target, state, pass, te, p: {line}",
                fields.len()
            ));
        }
        let measured = match fields[2] {
            "measured" => true,
            "pending" | "floor_pending" | "alignment_pending" | "resolution_pending" => false,
            other => {
                return Err(format!(
                    "matrix state '{other}' names no measured|pending state"
                ));
            }
        };
        let pass = match fields[3] {
            "true" => true,
            "false" => false,
            other => return Err(format!("matrix pass '{other}' is neither true nor false")),
        };
        nodes.insert(fields[0].to_string());
        nodes.insert(fields[1].to_string());
        cells.push((
            fields[0].to_string(),
            fields[1].to_string(),
            measured,
            measured && pass,
        ));
    }
    Ok((nodes.into_iter().collect(), cells))
}

fn read_null(path: &str) -> Result<Vec<f64>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| format!("the null ensemble at {path} is not readable"))?;
    let mut values = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for token in line.split_whitespace() {
            let v: f64 = token
                .parse()
                .map_err(|_| format!("null value '{token}' carries no number"))?;
            values.push(v);
        }
    }
    Ok(values)
}

fn run_matrix(path: &str) -> i32 {
    let (nodes, cells) = match read_matrix(path) {
        Ok(v) => v,
        Err(reason) => {
            eprintln!("ozzy: {reason}");
            return 2;
        }
    };
    println!(
        "ozzy matrix | artifact {path} | nodes {} | cells {}",
        nodes.len(),
        cells.len()
    );
    let index = |name: &str| nodes.iter().position(|n| n == name);
    let edges: Vec<(usize, usize)> = cells
        .iter()
        .filter(|(_, _, measured, pass)| *measured && *pass)
        .filter_map(|(d, t, _, _)| Some((index(d)?, index(t)?)))
        .collect();
    let trans = directed_transitivity(&edges);
    match trans.value {
        Some(v) => println!(
            "transitivity (descriptive network metric, not a causal rule) | closed {} / connected {} | {:.6}",
            trans.closed_triples, trans.connected_triples, v
        ),
        None => println!(
            "transitivity (descriptive network metric, not a causal rule) | pending — no connected triple (0 honored)"
        ),
    }
    let verdicts = negative_index_nodes(&nodes, &cells);
    let candidates: Vec<&str> = verdicts
        .iter()
        .filter(|v| v.state == NegativeIndexState::Candidate)
        .map(|v| v.node.as_str())
        .collect();
    let coupled = verdicts
        .iter()
        .filter(|v| v.state == NegativeIndexState::Coupled)
        .count();
    let pending = verdicts
        .iter()
        .filter(|v| v.state == NegativeIndexState::Pending)
        .count();
    println!(
        "negative index (candidate, not proof) | candidates {}: {} | coupled {} | pending {}",
        candidates.len(),
        if candidates.is_empty() {
            "none".to_string()
        } else {
            candidates.join(", ")
        },
        coupled,
        pending
    );
    0
}

fn run_null(args: &[String], observed_s: &str) -> i32 {
    let Some(null_path) = arg_value(args, "--null") else {
        eprintln!("ozzy: --observed needs --null <file>");
        return 2;
    };
    let Some(alpha_s) = arg_value(args, "--alpha") else {
        eprintln!("ozzy: --observed needs --alpha <q>");
        return 2;
    };
    let Some(family_s) = arg_value(args, "--family") else {
        eprintln!("ozzy: --observed needs --family <n>");
        return 2;
    };
    let observed: f64 = match observed_s.parse::<f64>() {
        Ok(v) if v.is_finite() => v,
        _ => {
            eprintln!("ozzy: --observed '{observed_s}' carries no finite number");
            return 2;
        }
    };
    let alpha: f64 = match alpha_s.parse::<f64>() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("ozzy: --alpha '{alpha_s}' carries no number");
            return 2;
        }
    };
    let family: usize = match family_s.parse() {
        Ok(v) if v > 0 => v,
        _ => {
            eprintln!("ozzy: --family '{family_s}' carries no positive count");
            return 2;
        }
    };
    let surrogates = match read_null(&null_path) {
        Ok(v) => v,
        Err(reason) => {
            eprintln!("ozzy: {reason}");
            return 2;
        }
    };
    match network_null_test(observed, &surrogates, alpha, family) {
        Ok(t) => {
            println!(
                "ozzy network null | observed {:.6e} | B {} | required {} | p {:.6} | threshold {:.6} | {}",
                t.observed,
                t.surrogates_used,
                t.required,
                t.p_value,
                t.threshold,
                if t.pass { "pass" } else { "silent" }
            );
            0
        }
        Err(NetworkNullWait::InsufficientSurrogates { given, required }) => {
            println!(
                "ozzy network null | pending — B = {given} < required {required} (B >= ceil(family / alpha); declared family {family} at alpha {alpha}) (0 honored)"
            );
            0
        }
        Err(NetworkNullWait::NoSurrogates) => {
            let required = network_null_required_surrogates(alpha, family);
            println!(
                "ozzy network null | pending — the ensemble carries no surrogate value (required {}) (0 honored)",
                match required {
                    Some(v) => v.to_string(),
                    None => "absent".to_string(),
                }
            );
            0
        }
        Err(NetworkNullWait::InvalidLevelOrFamily) => {
            eprintln!("ozzy: alpha {alpha} / family {family} carries no valid level");
            2
        }
        Err(NetworkNullWait::NonFinite) => {
            eprintln!("ozzy: observed or surrogate value is not finite");
            2
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
        return;
    }
    let matrix = arg_value(&args, "--matrix");
    let observed = arg_value(&args, "--observed");
    match (matrix, observed) {
        (Some(path), None) => exit(run_matrix(&path)),
        (None, Some(observed_s)) => exit(run_null(&args, &observed_s)),
        (Some(_), Some(_)) => {
            eprintln!("ozzy: --matrix and --observed name two modes — choose one");
            exit(2);
        }
        (None, None) => {
            usage();
            exit(2);
        }
    }
}
