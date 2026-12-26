use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;

const NETLOC: &str = "www.canfar.net";
const SOURCE_URL: &str = "https://www.canfar.net/storage/vault/file/AstroDataCitationDOI/CISTI.CANFAR/25.0066/data/table/chimefrbcat2.csv";
const COMPILER: &str = "tools/harvest/src/bin/chime_frb_compiler.rs";
const FORMAT: &str = "chime_frb_cat2";

const COL_DM: &str = "dm_fitb";
const COL_EXC_NE2001: &str = "dm_exc_ne2001";
const COL_EXC_YMW16: &str = "dm_exc_ymw16";

const OBS_DM: &str = "DM";
const OBS_DM_NE2001: &str = "DM_ne2001";
const OBS_DM_YMW16: &str = "DM_ymw16";

#[derive(Clone, PartialEq, Debug)]
struct Table {
    names: Vec<String>,
    rows: Vec<Vec<Option<f64>>>,
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn source_url(args: &[String]) -> String {
    match arg_value(args, "--url") {
        Some(u) => u,
        None => SOURCE_URL.to_string(),
    }
}

fn split_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

fn cell_num(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_csv(text: &str) -> Option<(Vec<String>, Vec<Vec<String>>)> {
    let mut lines = text.lines();
    let header_line = lines.next()?;
    let header_line = header_line
        .trim_start_matches('\u{feff}')
        .trim_end_matches('\r');
    if header_line.is_empty() {
        return None;
    }
    let header = split_fields(header_line);
    let mut rows = Vec::new();
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        rows.push(split_fields(line));
    }
    Some((header, rows))
}

fn column_index(header: &[String], name: &str) -> Option<usize> {
    header
        .iter()
        .position(|h| h.trim().eq_ignore_ascii_case(name))
}

fn observable_table(header: &[String], rows: &[Vec<String>]) -> Table {
    let names = vec![
        OBS_DM.to_string(),
        OBS_DM_NE2001.to_string(),
        OBS_DM_YMW16.to_string(),
    ];
    let i_dm = column_index(header, COL_DM);
    let i_ne = column_index(header, COL_EXC_NE2001);
    let i_ym = column_index(header, COL_EXC_YMW16);
    let cell = |row: &Vec<String>, idx: Option<usize>| -> Option<f64> {
        idx.and_then(|i| row.get(i)).and_then(|c| cell_num(c))
    };
    let out_rows = rows
        .iter()
        .map(|r| {
            let dm = cell(r, i_dm);
            let galactic = |idx: Option<usize>| match (dm, cell(r, idx)) {
                (Some(total), Some(excess)) => Some(total - excess),
                _ => None,
            };
            vec![dm, galactic(i_ne), galactic(i_ym)]
        })
        .collect();
    Table {
        names,
        rows: out_rows,
    }
}

fn encode_csv(table: &Table) -> Vec<u8> {
    let mut out = String::new();
    out.push_str(&table.names.join(","));
    out.push('\n');
    for row in &table.rows {
        let cells: Vec<String> = row
            .iter()
            .map(|cell| match cell {
                Some(v) => v.to_string(),
                None => String::new(),
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out.into_bytes()
}

fn parse_table_csv(bytes: &[u8]) -> Option<Table> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    let names: Vec<String> = header.split(',').map(str::to_string).collect();
    if names.is_empty() || names.iter().any(|n| n.is_empty()) {
        return None;
    }
    let mut rows = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() != names.len() {
            return None;
        }
        let mut row = Vec::with_capacity(cells.len());
        for cell in cells {
            if cell.is_empty() {
                row.push(None);
            } else {
                let v = cell.parse::<f64>().ok()?;
                if !v.is_finite() {
                    return None;
                }
                row.push(Some(v));
            }
        }
        rows.push(row);
    }
    Some(Table { names, rows })
}

fn stat(src: &str, table: &Table) {
    eprintln!("{src}: {} data row(s)", table.rows.len());
    for (j, name) in table.names.iter().enumerate() {
        let present = table.rows.iter().filter(|r| r[j].is_some()).count();
        eprintln!("  {name}: {present} value(s)");
    }
}

fn emit(src: &str, out: &str, table: &Table) {
    if table.rows.is_empty() {
        eprintln!("{out}: 0 rows — the CSV stays unwritten (0 honored)");
        std::process::exit(1);
    }
    let bytes_out = encode_csv(table);
    if std::fs::write(out, &bytes_out).is_err() {
        eprintln!("write {out} returned void");
        std::process::exit(1);
    }
    match parse_table_csv(&bytes_out) {
        Some(parsed) if parsed == *table => {
            eprintln!(
                "{out}: {} row(s), {} column(s), {} B — CSV roundtrip parses",
                table.rows.len(),
                table.names.len(),
                bytes_out.len()
            );
        }
        Some(parsed) => {
            eprintln!(
                "{out}: roundtrip parses {} row(s) but differs from the emitted set",
                parsed.rows.len()
            );
            std::process::exit(1);
        }
        None => {
            eprintln!("{out}: CSV roundtrip parse void — the asset stays unverified");
            std::process::exit(1);
        }
    }
    let out_name = match std::path::Path::new(out).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => out.to_string(),
    };
    println!("url local/{NETLOC}/{out_name}");
    println!("origin {src}");
    println!("compiler {COMPILER}");
    println!("sha256 {}", sha256_hex(&bytes_out));
    println!("format {FORMAT}");
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let stat_mode = args.iter().any(|a| a == "--stat");
    if args.iter().any(|a| a == "--out-bin") {
        eprintln!("chime_frb: --out-bin refused — the observable CSV is the asset");
        std::process::exit(1);
    }
    let out = match arg_value(&args, "--out") {
        Some(o) => o,
        None => "chime_frb_cat2.csv".to_string(),
    };
    let (src, text) = match arg_value(&args, "--file") {
        Some(path) => match std::fs::read(&path) {
            Ok(bytes) => (path, String::from_utf8_lossy(&bytes).into_owned()),
            Err(_) => {
                eprintln!("{path}: the CSV stays unread");
                std::process::exit(1);
            }
        },
        None => {
            let url = source_url(&args);
            match fetch_raw_bytes(&url) {
                Some(bytes) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    (url, text)
                }
                None => {
                    eprintln!("{url}: the CSV stays unfetched");
                    std::process::exit(1);
                }
            }
        }
    };
    let Some((header, rows)) = parse_csv(&text) else {
        eprintln!("{src}: the header row is absent — the CSV stays unparsed");
        std::process::exit(1);
    };
    let table = observable_table(&header, &rows);
    if stat_mode {
        stat(&src, &table);
        return;
    }
    emit(&src, &out, &table);
    if ci_mode && !keep_local(NETLOC, &out) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn csv_roundtrip_preserves_absence() {
        let t = Table {
            names: vec!["a".to_string(), "b".to_string()],
            rows: vec![vec![Some(1.5), None], vec![None, Some(-2.0)]],
        };
        let bytes = encode_csv(&t);
        assert_eq!(parse_table_csv(&bytes), Some(t));
        assert_eq!(String::from_utf8(bytes).unwrap(), "a,b\n1.5,\n,-2\n");
    }

    #[test]
    fn csv_reader_rejects_foreign_and_ragged_rows() {
        assert!(parse_table_csv(b"not,a,table\n1,2\n").is_none());
        assert!(parse_table_csv(b"a,b\n1\n").is_none());
        assert!(parse_table_csv(b"a\nNaN\n").is_none());
    }

    #[test]
    fn observable_table_derives_galactic_dm() {
        let head = "tns_name,dm_fitb,dm_exc_ne2001,dm_exc_ymw16";
        let text = format!("{head}\nFRB1,460.8,410.8,420.8\nFRB2,nan,nan,nan\nFRB3,100.0,,90.0\n");
        let (header, rows) = parse_csv(&text).unwrap();
        let t = observable_table(&header, &rows);
        assert_eq!(t.names, vec!["DM", "DM_ne2001", "DM_ymw16"]);
        assert_eq!(t.rows.len(), 3);
        assert!(approx(t.rows[0][0].unwrap(), 460.8));
        assert!(approx(t.rows[0][1].unwrap(), 50.0));
        assert!(approx(t.rows[0][2].unwrap(), 40.0));
        assert_eq!(t.rows[1], vec![None, None, None]);
        assert!(approx(t.rows[2][0].unwrap(), 100.0));
        assert_eq!(t.rows[2][1], None);
        assert!(approx(t.rows[2][2].unwrap(), 10.0));
    }

    #[test]
    fn split_fields_keeps_quoted_commas() {
        let row = split_fields("\"a,b\",1,FRB,x");
        assert_eq!(row, vec!["a,b", "1", "FRB", "x"]);
    }
}
