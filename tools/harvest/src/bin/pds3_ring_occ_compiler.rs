use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::pds3_ring_occ::parse_raw;
use omegaflow::archivar::sha256::sha256_hex;

const NETLOC: &str = "pds-rings.seti.org";
const ROUTES: [&str; 2] = [
    "https://pds-rings.seti.org/holdings/volumes/VG_28xx/VG_2803/S_RINGS/EDITDATA/",
    "https://pds-rings.seti.org/holdings/volumes/VG_28xx/VG_2803/U_RINGS/EDITDATA/",
];

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn hrefs(text: &str) -> Vec<String> {
    let low = text.to_ascii_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut from = 0usize;
    while let Some(p) = low[from..].find("href=\"") {
        let start = from + p + 6;
        let Some(end) = low[start..].find('"') else {
            break;
        };
        out.push(text[start..start + end].to_string());
        from = start + end;
    }
    out
}

fn fetch_or_read(spec: &str) -> Option<Vec<u8>> {
    if spec.starts_with("http://") || spec.starts_with("https://") {
        fetch_raw_bytes(spec)
    } else {
        std::fs::read(spec).ok()
    }
}

fn verify_entry(name: &str, label_url: &str, dat_url: &str) -> bool {
    let Some(label_bytes) = fetch_or_read(label_url) else {
        eprintln!("{name}: label fetch void ({label_url})");
        return false;
    };
    let Ok(label_text) = std::str::from_utf8(&label_bytes) else {
        eprintln!("{name}: label not utf8");
        return false;
    };
    let Some(dat_bytes) = fetch_or_read(dat_url) else {
        eprintln!("{name}: data fetch void ({dat_url})");
        return false;
    };
    let Some(file) = parse_raw(&dat_bytes, label_text, name) else {
        eprintln!(
            "{name}: {} byte(s) carry no measured IEEE_REAL pair series — the raw source stays unread (0 honored)",
            dat_bytes.len()
        );
        return false;
    };
    let trailing = dat_bytes.len() % 8;
    if trailing > 0 {
        eprintln!(
            "{name}: {trailing} trailing byte(s) after {} sample(s)",
            file.samples.len()
        );
    }
    let first = match file.samples.first() {
        Some(s) => s,
        None => return false,
    };
    let last = match file.samples.last() {
        Some(s) => s,
        None => return false,
    };
    eprintln!(
        "{name}: raw PDS3 pair kept ({} samples, direction {}, radius {}..{} km, sha256 {})",
        file.samples.len(),
        file.direction,
        first.radius_km,
        last.radius_km,
        sha256_hex(&dat_bytes)
    );
    true
}

fn collect_dir(dir_url: &str) -> usize {
    let Some(bytes) = fetch_raw_bytes(dir_url) else {
        eprintln!("{dir_url}: listing fetch void");
        return 0;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        eprintln!("{dir_url}: listing not utf8");
        return 0;
    };
    let mut names: Vec<String> = hrefs(text)
        .into_iter()
        .filter(|h| h.ends_with(".DAT"))
        .map(|h| {
            h.trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    names.sort();
    names.dedup();
    let base_trim = dir_url.trim_end_matches('/');
    let mut verified = 0usize;
    for name in &names {
        let Some(stem) = name.strip_suffix(".DAT") else {
            continue;
        };
        let label_url = format!("{base_trim}/{stem}.LBL");
        let dat_url = format!("{base_trim}/{name}");
        if verify_entry(name, &label_url, &dat_url) {
            verified += 1;
        }
    }
    verified
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if arg_value(&args, "--out").is_some() || arg_value(&args, "--out-bin").is_some() {
        eprintln!(
            "pds3_ring_occ_compiler: --out refused — the raw PDS3 .DAT/.LBL pair is the asset"
        );
        std::process::exit(2);
    }
    if args.iter().any(|a| a == "--probe") {
        eprintln!(
            "pds3_ring_occ_compiler: --probe <dat> --label <label|url> — the raw PDS3 pair parses"
        );
    }
    let mut verified = 0usize;
    match (arg_value(&args, "--dat"), arg_value(&args, "--label")) {
        (Some(dat), Some(label)) => {
            let name = dat
                .rsplit('/')
                .next()
                .unwrap_or(&dat)
                .split_once('?')
                .map(|(h, _)| h)
                .unwrap_or(&dat)
                .to_string();
            if verify_entry(&name, &label, &dat) {
                verified += 1;
            } else {
                std::process::exit(1);
            }
        }
        (Some(_), None) | (None, Some(_)) => {
            eprintln!("--dat <file|url> and --label <file|url> come as a pair");
            std::process::exit(1);
        }
        (None, None) => {
            for route in ROUTES {
                verified += collect_dir(route);
            }
        }
    }
    if verified == 0 {
        eprintln!("no raw ring-occultation pair verified — nothing written (0 honored)");
        std::process::exit(1);
    }
    eprintln!(
        "{verified} raw PDS3 ring-occultation pair(s) verified — no compiled derivative written ({NETLOC})"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hrefs_keep_dat_names_from_a_listing() {
        let listing = "<a href=\"RS1D1SCI.DAT\">x</a> <a href=\"RS1D1SCI.LBL\">y</a>";
        let names: Vec<String> = hrefs(listing)
            .into_iter()
            .filter(|h| h.ends_with(".DAT"))
            .collect();
        assert_eq!(names, vec!["RS1D1SCI.DAT"]);
    }
}
