use crate::json;
use crate::net::{get, urlencode};

const TAP: &str = "https://tapvizier.cds.unistra.fr/TAPVizieR/tap/sync";
const CFA_ASU: &str = "https://vizier.cfa.harvard.edu/viz-bin/asu-tsv";
const WEB: &str = "https://vizier.cfa.harvard.edu/viz-bin/VizieR?-source=";

fn tap_url(query: &str, max: usize) -> String {
    let adql = format!(
        "SELECT TOP {} table_name, description FROM TAP_SCHEMA.tables WHERE description LIKE '%{}%'",
        max,
        query.replace('\'', "''")
    );
    format!(
        "{}?request=doQuery&lang=adql&format=json&query={}",
        TAP,
        urlencode(&adql)
    )
}

fn cfa_asu_url(query: &str, max: usize) -> String {
    format!(
        "{}?-words={}&-out.max={}",
        CFA_ASU,
        urlencode(query),
        max.clamp(1, 20)
    )
}

pub fn vizier_lines(query: &str, max: usize) -> Vec<String> {
    let last = match get(&cfa_asu_url(query, max), &[], "25") {
        Some(f) if f.status == Some(200) => {
            let out = parse_vizier_asu(&f.body, max);
            return if out.is_empty() {
                vec![format!("absent — vizier carries no table: {}", query)]
            } else {
                out
            };
        }
        Some(f) => format!("CfA ASU HTTP {}", f.status_text()),
        None => "CfA ASU timeout/no network".to_string(),
    };
    match get(&tap_url(query, max), &[], "15") {
        Some(f) if f.status == Some(200) => match json::parse(&f.body) {
            Some(v) => {
                let out = parse_vizier(&v, max);
                if out.is_empty() {
                    vec![format!(
                        "absent — vizier carries no table: {} ({last}; TAP empty)",
                        query
                    )]
                } else {
                    out
                }
            }
            None => vec![format!(
                "pending — vizier: {last}; TAP response carries no JSON"
            )],
        },
        Some(f) => vec![format!(
            "pending — vizier: {last}; TAP HTTP {}",
            f.status_text()
        )],
        None => vec![format!("pending — vizier: {last}; TAP timeout/no network")],
    }
}

fn parse_vizier_asu(body: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut table: Option<String> = None;
    for line in body.lines() {
        if let Some(name) = line.strip_prefix("#Name:") {
            let name = name.trim();
            if name.matches('/').count() >= 2 {
                table = Some(name.to_string());
            } else {
                table = None;
            }
            continue;
        }
        if let Some(title) = line.strip_prefix("#Title:") {
            let Some(name) = table.take() else {
                continue;
            };
            let mut line = format!("url {}{}\ttable: {}", WEB, name, name);
            let title = title.trim();
            if !title.is_empty() {
                line.push_str(&format!("\tdescription: {}", title));
            }
            out.push(line);
            if out.len() >= max {
                break;
            }
        }
    }
    out
}

fn clean_table(name: &str) -> String {
    name.trim_matches('"').to_string()
}

fn row_line(row: &json::Json) -> Option<String> {
    let cells = row.as_arr()?;
    let table = cells.first().and_then(|c| c.as_str()).map(clean_table)?;
    if table.is_empty() {
        return None;
    }
    match cells.get(1).and_then(|c| c.as_str()) {
        Some(description) if !description.is_empty() => Some(format!(
            "url {}{}\ttable: {}\tdescription: {}",
            WEB, table, table, description
        )),
        _ => Some(format!("url {}{}\ttable: {}", WEB, table, table)),
    }
}

fn parse_vizier(v: &json::Json, max: usize) -> Vec<String> {
    let Some(rows) = v.get("data").and_then(|d| d.as_arr()) else {
        return Vec::new();
    };
    rows.iter().take(max).filter_map(row_line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{"metadata":[{"name":"table_name","description":"the table name","datatype":"CHAR","arraysize":"64*","ucd":"Metadata"},{"name":"description","description":"description","datatype":"CHAR","arraysize":"255*","ucd":"Metadata"}],"data":[["\"J/A+A/481/593/table1\"","Velocity measurements for 512 objects in the galaxy cluster Abell 2163 ( Maurogordato S., Cappi A.)"],["\"J/A+A/587/A153/galaxy\"","New galaxy cluster candidates in VISION ( Meingast S., Alves J.)"]]}"#;

    #[test]
    fn reads_table_and_description() {
        let v = json::parse(FIXTURE).unwrap();
        assert_eq!(
            parse_vizier(&v, 10),
            vec![
                "url https://vizier.cfa.harvard.edu/viz-bin/VizieR?-source=J/A+A/481/593/table1\ttable: J/A+A/481/593/table1\tdescription: Velocity measurements for 512 objects in the galaxy cluster Abell 2163 ( Maurogordato S., Cappi A.)".to_string(),
                "url https://vizier.cfa.harvard.edu/viz-bin/VizieR?-source=J/A+A/587/A153/galaxy\ttable: J/A+A/587/A153/galaxy\tdescription: New galaxy cluster candidates in VISION ( Meingast S., Alves J.)".to_string()
            ]
        );
    }

    #[test]
    fn caps_at_max() {
        let v = json::parse(FIXTURE).unwrap();
        assert_eq!(parse_vizier(&v, 1).len(), 1);
    }

    #[test]
    fn a_missing_description_is_not_invented() {
        let v = json::parse(r#"{"data":[["\"B/astorb/astorb\""]]}"#).unwrap();
        assert_eq!(
            parse_vizier(&v, 10),
            vec![
                "url https://vizier.cfa.harvard.edu/viz-bin/VizieR?-source=B/astorb/astorb\ttable: B/astorb/astorb"
                    .to_string()
            ]
        );
    }
    #[test]
    fn cfa_asu_headers_become_table_lines_and_skip_catalog_names() {
        let body = "#RESOURCE=yCat_1324\n#Name: I/324\n#Title: The Initial Gaia Source List\n#Name: I/324/igsl3\n#Title: the IGSL3 data release\n#Name: I/337/tgas\n#Title: TGAS subset\n";
        let out = parse_vizier_asu(body, 10);
        assert_eq!(out.len(), 2);
        assert!(
            out[0].starts_with(
                "url https://vizier.cfa.harvard.edu/viz-bin/VizieR?-source=I/324/igsl3"
            )
        );
        assert!(out[0].contains("table: I/324/igsl3"));
        assert!(out[0].contains("description: the IGSL3 data release"));
        assert!(out[1].contains("table: I/337/tgas"));
    }

    #[test]
    fn cfa_asu_url_carries_words_and_cap() {
        let url = cfa_asu_url("Gaia DR3", 4);
        assert!(
            url.starts_with("https://vizier.cfa.harvard.edu/viz-bin/asu-tsv?-words=Gaia%20DR3"),
            "{url}"
        );
        assert!(url.ends_with("&-out.max=4"), "{url}");
    }
}
