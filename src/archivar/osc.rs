use crate::archivar::json::{JsonVal, jnum, jstr, parse_json as parse_json_value};
use crate::archivar::sexagesimal::{sexagesimal_dec_to_deg, sexagesimal_ra_to_deg};

#[derive(Clone, PartialEq, Debug)]
pub struct Table {
    pub names: Vec<String>,
    pub rows: Vec<Vec<Option<f64>>>,
}

pub const RA_NAMES: &[&str] = &["ra", "right ascension"];
pub const DEC_NAMES: &[&str] = &["dec", "decl", "declination"];

pub fn column_index(names: &[String], wanted: &[&str]) -> Option<usize> {
    names.iter().position(|name| {
        let n = name.trim();
        wanted.iter().any(|w| n.eq_ignore_ascii_case(w))
    })
}

fn ra_deg(s: &str) -> Option<f64> {
    let t = s.trim();
    match t.parse::<f64>() {
        Ok(v) if v.is_finite() => Some(v),
        _ => sexagesimal_ra_to_deg(t),
    }
}

fn dec_deg(s: &str) -> Option<f64> {
    let t = s.trim();
    match t.parse::<f64>() {
        Ok(v) if v.is_finite() => Some(v),
        _ => sexagesimal_dec_to_deg(t),
    }
}

fn item_row(item: &JsonVal) -> Vec<Option<f64>> {
    let ra = match jstr(item, "ra") {
        Some(s) => ra_deg(&s),
        None => None,
    };
    let dec = match jstr(item, "dec") {
        Some(s) => dec_deg(&s),
        None => None,
    };
    let z = match jnum(item, "z") {
        Some(v) if v.is_finite() => Some(v),
        _ => None,
    };
    let mag = match jnum(item, "mag") {
        Some(v) if v.is_finite() => Some(v),
        _ => None,
    };
    vec![ra, dec, z, mag]
}

fn page_items(root: &JsonVal) -> Vec<&JsonVal> {
    match root {
        JsonVal::Obj(map) => match map.get("items") {
            Some(JsonVal::Arr(arr)) => arr.iter().collect(),
            _ => Vec::new(),
        },
        JsonVal::Arr(arr) => arr.iter().collect(),
        _ => Vec::new(),
    }
}

fn table_from_root(root: &JsonVal, rows: &mut Vec<Vec<Option<f64>>>) {
    for item in page_items(root) {
        rows.push(item_row(item));
    }
}

pub fn parse_json(bytes: &[u8]) -> Option<Table> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut frames: Vec<&str> = Vec::new();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut start: Option<usize> = None;
    for (i, ch) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' if depth > 0 => in_string = true,
            '{' | '[' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' | ']' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                if depth == 0 {
                    let s = start.take()?;
                    frames.push(&text[s..=i]);
                }
            }
            c if !c.is_whitespace() && depth == 0 => return None,
            _ => {}
        }
    }
    if depth != 0 || frames.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    for frame in frames {
        let root = parse_json_value(frame)?;
        table_from_root(&root, &mut rows);
    }
    if rows.is_empty() {
        return None;
    }
    let names = vec![
        "ra".to_string(),
        "dec".to_string(),
        "redshift".to_string(),
        "max_app_mag".to_string(),
    ];
    Some(Table { names, rows })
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
    fn raw_json_keeps_absence() {
        let t = parse_json(page_fixture().as_bytes()).expect("raw JSON parses");
        assert_eq!(t.names, vec!["ra", "dec", "redshift", "max_app_mag"]);
        assert_eq!(t.rows.len(), 2);
        assert!((t.rows[0][0].expect("ra") - 49.1742834).abs() < 1e-4);
        assert_eq!(t.rows[1][2], None);
        assert_eq!(t.rows[1][3], None);
    }

    #[test]
    fn json_lines_are_merged() {
        let text = format!("{}\n{}\n", page_fixture(), page_fixture());
        let t = parse_json(text.as_bytes()).expect("JSON lines parse");
        assert_eq!(t.rows.len(), 4);
    }

    #[test]
    fn rejects_foreign_or_empty_json() {
        assert!(parse_json(b"").is_none());
        assert!(parse_json(b"XXXX").is_none());
    }

    #[test]
    fn column_index_reads_ra_dec_by_name_and_refuses_absence() {
        let names = vec![
            "name".to_string(),
            "RA".to_string(),
            "declination".to_string(),
        ];
        assert_eq!(column_index(&names, RA_NAMES), Some(1));
        assert_eq!(column_index(&names, DEC_NAMES), Some(2));
        assert_eq!(column_index(&names, &["max_app_mag"]), None);
    }
}
