use omegaflow::spectral::{XpStar, parse_xp_spectra_csv, write_xp_spectra_csv};

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn merge_parts(parts: &[String]) -> Option<(f64, Vec<XpStar>)> {
    let mut stars: Vec<XpStar> = Vec::new();
    let mut epoch: Option<f64> = None;
    for text in parts {
        let (e, mut s) = parse_xp_spectra_csv(text)?;
        match epoch {
            None => epoch = Some(e),
            Some(prev) if prev == e => {}
            Some(_) => return None,
        }
        stars.append(&mut s);
    }
    Some((epoch?, stars))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = match arg_value(&args, "--out") {
        Some(p) => p,
        None => {
            eprintln!("--out absent — the merged catalog path is undeclared");
            std::process::exit(1);
        }
    };
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" {
            i += 2;
            continue;
        }
        if args[i].starts_with("--") {
            i += 1;
            continue;
        }
        match std::fs::read_to_string(&args[i]) {
            Ok(text) => parts.push(text),
            Err(_) => {
                eprintln!("read {} returned void", args[i]);
                std::process::exit(1);
            }
        }
        i += 1;
    }
    if parts.is_empty() {
        eprintln!("no part paths given — the merge stays unwritten");
        std::process::exit(1);
    }
    let (epoch, stars) = match merge_parts(&parts) {
        Some(v) => v,
        None => {
            eprintln!("a part returned void or an epoch differs — the merge stays unwritten");
            std::process::exit(1);
        }
    };
    if stars.is_empty() {
        eprintln!("no stars across the parts — the merge stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let csv = write_xp_spectra_csv(epoch, &stars);
    if std::fs::write(&out, csv.as_bytes()).is_err() {
        eprintln!("write {} returned void", out);
        std::process::exit(1);
    }
    match parse_xp_spectra_csv(&csv) {
        Some((e, parsed)) if e == epoch && parsed.len() == stars.len() => {
            eprintln!(
                "{}: {} stars from {} parts, epoch_tdb {} — the merge parses ({} B)",
                out,
                parsed.len(),
                parts.len(),
                e,
                csv.len()
            );
        }
        _ => {
            eprintln!("{}: roundtrip parse void — the merge stays unverified", out);
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn star(id: u64) -> XpStar {
        XpStar {
            source_id: id,
            ra: 1.0,
            dec: 2.0,
            plx_mas: 10.0,
            bins: vec![(400.0, 10.0, 1.0), (410.0, 10.0, 2.0)],
        }
    }

    #[test]
    fn merge_parts_concatenates_across_parts() {
        let a = write_xp_spectra_csv(42.0, &[star(1), star(2)]);
        let b = write_xp_spectra_csv(42.0, &[star(3)]);
        let (epoch, stars) = merge_parts(&[a, b]).expect("merge holds");
        assert_eq!(epoch, 42.0);
        assert_eq!(stars.len(), 3);
        assert_eq!(stars[0].source_id, 1);
        assert_eq!(stars[2].source_id, 3);
    }

    #[test]
    fn merge_parts_refuses_a_mixed_epoch() {
        let a = write_xp_spectra_csv(42.0, &[star(1)]);
        let b = write_xp_spectra_csv(43.0, &[star(2)]);
        assert!(merge_parts(&[a, b]).is_none());
    }

    #[test]
    fn merge_parts_roundtrips() {
        let a = write_xp_spectra_csv(7.0, &[star(5)]);
        let b = write_xp_spectra_csv(7.0, &[star(6)]);
        let (epoch, stars) = merge_parts(&[a, b]).expect("merge holds");
        let csv = write_xp_spectra_csv(epoch, &stars);
        let (e, parsed) = parse_xp_spectra_csv(&csv).expect("roundtrip holds");
        assert_eq!(e, 7.0);
        assert_eq!(parsed.len(), 2);
    }
}
