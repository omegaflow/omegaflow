use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::osc;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::{JsonVal, jnum, parse_json};
use omegaflow::cdn::keep_local;

const NETLOC: &str = "sne.space";
const API_BASE: &str = "https://sne.space/api/transients?format=json&limit=250&page=";
const COMPILER: &str = "tools/harvest/src/bin/osc_compiler.rs";
const FORMAT: &str = "osc_transients";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_next(root: &JsonVal) -> bool {
    match jnum(root, "has_next") {
        Some(v) => v != 0.0,
        None => false,
    }
}

fn fetch_pages(base: &str, max_pages: usize) -> Option<Vec<String>> {
    let mut bodies = Vec::new();
    let mut page = 1usize;
    while page <= max_pages {
        let url = format!("{base}{page}");
        let bytes = fetch_raw_bytes(&url)?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let root = parse_json(&text)?;
        let next = has_next(&root);
        bodies.push(text);
        if !next {
            break;
        }
        page += 1;
    }
    Some(bodies)
}

fn emit(src: &str, out: &str, raw: &[u8]) {
    let Some(table) = osc::parse_json(raw) else {
        eprintln!(
            "{out}: the JSON carries no observable row — the JSON stays unwritten (0 honored)"
        );
        std::process::exit(1);
    };
    if let Some(parent) = std::path::Path::new(out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(out, raw).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    eprintln!(
        "{out}: {} row(s), {} column(s), {} B — raw JSON parses",
        table.rows.len(),
        table.names.len(),
        raw.len()
    );
    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{NETLOC}/{out_name}");
    println!("origin {src}");
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(raw));
    println!("format {FORMAT}");
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let stat_mode = args.iter().any(|a| a == "--stat");
    let out = match arg_value(&args, "--out") {
        Some(o) => o,
        None => "osc_transients.json".to_string(),
    };
    let max_pages = match arg_value(&args, "--max-pages") {
        Some(v) => match v.parse::<usize>() {
            Ok(n) => n,
            Err(_) => 100_000,
        },
        None => 100_000,
    };
    let (src, raw): (String, Vec<u8>) = match arg_value(&args, "--file") {
        Some(path) => match std::fs::read(&path) {
            Ok(bytes) => {
                if parse_json(&String::from_utf8_lossy(&bytes)).is_none() {
                    eprintln!("{path}: the JSON stays unparsed");
                    std::process::exit(1);
                }
                (path, bytes)
            }
            Err(_) => {
                eprintln!("{path}: the JSON stays unread");
                std::process::exit(1);
            }
        },
        None => {
            let base = match arg_value(&args, "--url") {
                Some(u) => u,
                None => API_BASE.to_string(),
            };
            match fetch_pages(&base, max_pages) {
                Some(pages) => {
                    let text = pages.join("\n");
                    (base, text.into_bytes())
                }
                None => {
                    eprintln!("{base}: the JSON stays unfetched");
                    std::process::exit(1);
                }
            }
        }
    };
    let Some(table) = osc::parse_json(&raw) else {
        eprintln!("{src}: the JSON carries no observable row");
        std::process::exit(1);
    };
    if stat_mode {
        eprintln!("{src}: {} data row(s)", table.rows.len());
        for (j, name) in table.names.iter().enumerate() {
            let present = table.rows.iter().filter(|r| r[j].is_some()).count();
            eprintln!("  {name}: {present} value(s)");
        }
        return;
    }
    emit(&src, &out, &raw);
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_fixture() -> &'static str {
        r#"{"total":2,"page":1,"limit":250,"pages":1,"has_next":false,"items":[
            {"name":"SN1","ra":"03:16:41.828","dec":"+80:48:09.12","z":0.0077,"mag":19.08},
            {"name":"SN2","ra":"02:25:05.075","dec":"+22:13:11.52","z":null,"mag":null}
        ]}"#
    }

    #[test]
    fn page_items_reads_sexagesimal_position_and_magnitude() {
        let root = parse_json(page_fixture()).expect("fixture parses");
        assert!(!has_next(&root));
        let t = osc::parse_json(page_fixture().as_bytes()).expect("raw JSON parses");
        assert_eq!(t.names, vec!["ra", "dec", "redshift", "max_app_mag"]);
        assert!((t.rows[0][0].expect("ra") - 49.1742834).abs() < 1e-4);
        assert_eq!(t.rows[0][2], Some(0.0077));
        assert_eq!(t.rows[0][3], Some(19.08));
    }

    #[test]
    fn absent_magnitude_and_redshift_stay_none() {
        let t = osc::parse_json(page_fixture().as_bytes()).expect("raw JSON parses");
        assert_eq!(t.rows[1][2], None);
        assert_eq!(t.rows[1][3], None);
    }
}
