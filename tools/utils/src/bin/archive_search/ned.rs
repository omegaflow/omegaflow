use crate::json;
use crate::net::{get, urlencode};

const ENDPOINT: &str = "https://ned.ipac.caltech.edu/tap/sync";
const API: &str = "https://ned.ipac.caltech.edu/NED::API/ConeSearchByTarget";
const BYNAME_URL: &str = "https://ned.ipac.caltech.edu/byname?objname=";

fn tap_url(query: &str, max: usize) -> String {
    let escaped = query.trim().to_uppercase().replace('\'', "''");
    let adql = format!(
        "SELECT TOP {} prefname, ra, dec FROM NEDTAP.objdir WHERE prefname LIKE '{}%'",
        max, escaped
    );
    format!(
        "{}?request=doQuery&lang=adql&format=json&query={}",
        ENDPOINT,
        urlencode(&adql)
    )
}

fn api_url(query: &str, max: usize) -> String {
    format!(
        "{}?TARGET={}&RADIUS=1&MAXREC={}",
        API,
        urlencode(query.trim()),
        max.clamp(1, 1000)
    )
}

pub fn ned_lines(query: &str, max: usize) -> Vec<String> {
    let needle = query.trim();
    if needle.is_empty() {
        return vec!["pending — no ned query".to_string()];
    }
    let mut last = "no NED endpoint answered".to_string();
    for _ in 0..2 {
        match get(&api_url(needle, max), &[], "20") {
            Some(f) if f.status == Some(200) => {
                let out = parse_ned_votable(&f.body, max);
                if !out.is_empty() {
                    return out;
                }
                last = "NED API returned no rows".to_string();
                break;
            }
            Some(f) => last = format!("NED API HTTP {}", f.status_text()),
            None => last = "NED API timeout/no network".to_string(),
        }
    }
    match get(&tap_url(needle, max), &[], "15") {
        Some(f) if f.status == Some(200) => {
            let Some(v) = json::parse(&f.body) else {
                return vec![format!(
                    "pending — ned: {last}; TAP response carries no JSON"
                )];
            };
            let out = parse_ned(&v, max);
            if out.is_empty() {
                vec![format!(
                    "absent — ned carries no object: {} ({last})",
                    needle
                )]
            } else {
                out
            }
        }
        Some(f) => vec![format!(
            "pending — ned: {last}; TAP HTTP {}",
            f.status_text()
        )],
        None => vec![format!("pending — ned: {last}; TAP timeout/no network")],
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn td_cells(row: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = row;
    while let Some(pos) = rest.find("<TD") {
        let tail = &rest[pos + 3..];
        let Some(gt) = tail.find('>') else {
            break;
        };
        if tail[..gt].ends_with('/') {
            out.push(String::new());
            rest = &tail[gt + 1..];
            continue;
        }
        let inner = &tail[gt + 1..];
        let Some(end) = inner.find("</TD>") else {
            break;
        };
        out.push(xml_unescape(inner[..end].trim()));
        rest = &inner[end + 5..];
    }
    out
}

fn parse_ned_votable(body: &str, max: usize) -> Vec<String> {
    let mut fields: Vec<String> = Vec::new();
    let mut rest = body;
    while let Some(pos) = rest.find("<FIELD") {
        let tail = &rest[pos + 6..];
        let Some(end) = tail.find('>') else {
            break;
        };
        let tag = &tail[..end];
        if let Some(name) = attr(tag, "ID").or_else(|| attr(tag, "name")) {
            fields.push(name);
        }
        rest = &tail[end + 1..];
    }
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(pos) = rest.find("<TR>") {
        let tail = &rest[pos + 4..];
        let Some(end) = tail.find("</TR>") else {
            break;
        };
        let row = &tail[..end];
        rest = &tail[end + 5..];
        let cells = td_cells(row);
        let field = |name: &str| -> Option<String> {
            let i = fields.iter().position(|f| f == name)?;
            cells
                .get(i)
                .filter(|v| !v.is_empty())
                .map(|v| v.to_string())
        };
        let Some(main_id) = field("prefname").or_else(|| field("name")) else {
            continue;
        };
        let mut line = format!("url {}{}", BYNAME_URL, urlencode(&main_id));
        line.push_str(&format!("\tmain_id: {}", main_id));
        if let Some(ra) = field("ra") {
            line.push_str(&format!("\tra: {}", ra));
        }
        if let Some(dec) = field("dec") {
            line.push_str(&format!("\tdec: {}", dec));
        }
        out.push(line);
        if out.len() >= max {
            break;
        }
    }
    out
}

fn cell_str(cell: &json::Json) -> Option<String> {
    match cell {
        json::Json::Null => None,
        json::Json::Str(s) => Some(s.clone()),
        json::Json::Num(n) if n.is_finite() => Some(n.to_string()),
        json::Json::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn row_line(row: &json::Json, columns: &[&str]) -> Option<String> {
    let cells = row.as_arr()?;
    let field = |name: &str| -> Option<String> {
        let i = columns.iter().position(|c| *c == name)?;
        cells.get(i).and_then(cell_str)
    };
    let main_id = field("prefname")?;
    if main_id.is_empty() {
        return None;
    }
    let mut line = format!("url {}{}", BYNAME_URL, urlencode(&main_id));
    line.push_str(&format!("\tmain_id: {}", main_id));
    if let Some(ra) = field("ra") {
        line.push_str(&format!("\tra: {}", ra));
    }
    if let Some(dec) = field("dec") {
        line.push_str(&format!("\tdec: {}", dec));
    }
    Some(line)
}

fn parse_ned(v: &json::Json, max: usize) -> Vec<String> {
    let columns: Vec<&str> = match v.get("metadata").and_then(|m| m.as_arr()) {
        Some(m) => m
            .iter()
            .filter_map(|c| c.get("name").and_then(|n| n.as_str()))
            .collect(),
        None => Vec::new(),
    };
    let Some(rows) = v.get("data").and_then(|d| d.as_arr()) else {
        return Vec::new();
    };
    rows.iter()
        .take(max)
        .filter_map(|r| row_line(r, &columns))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"metadata":[{"name":"prefname","description":"preferred object name","datatype":"CHAR","arraysize":"30","ucd":"meta.id.cross"},{"name":"ra","description":"RA in decimal degrees of the object Equatorial Coordinate System, J2000.0","datatype":"DOUBLE","unit":"deg","ucd":"pos.eq.ra"},{"name":"dec","description":"DEC in decimal degrees of the object Equatorial Coordinate System, J2000.0","datatype":"DOUBLE","unit":"deg","ucd":"pos.eq.dec"}],"data":[["NGC 7812",0.7268228,-34.2356685],["NGC 7814",0.8121263,16.1453085],["NGC 7808",0.8838602,-10.7446759]]}"#;

    #[test]
    fn reads_metadata_and_rows_into_url_lines() {
        let v = json::parse(SAMPLE).unwrap();
        let out = parse_ned(&v, 10);
        assert_eq!(out.len(), 3);
        assert!(out[0].starts_with("url https://ned.ipac.caltech.edu/byname?objname=NGC%207812"));
        assert!(out[0].contains("\tmain_id: NGC 7812"));
        assert!(out[0].contains("\tra: 0.7268228"));
        assert!(out[0].contains("\tdec: -34.2356685"));
        assert!(out[2].starts_with("url https://ned.ipac.caltech.edu/byname?objname=NGC%207808"));
    }

    #[test]
    fn caps_at_max() {
        let v = json::parse(SAMPLE).unwrap();
        assert_eq!(parse_ned(&v, 2).len(), 2);
    }

    #[test]
    fn a_null_coordinate_is_omitted_never_written() {
        let body = r#"{"metadata":[{"name":"prefname"},{"name":"ra"},{"name":"dec"}],"data":[["MESSIER 031",null,41.269]]}"#;
        let v = json::parse(body).unwrap();
        assert_eq!(
            parse_ned(&v, 10),
            vec![
                "url https://ned.ipac.caltech.edu/byname?objname=MESSIER%20031\tmain_id: MESSIER 031\tdec: 41.269"
                    .to_string()
            ]
        );
    }
    #[test]
    fn reads_the_ned_api_votable_rows() {
        let body = r#"<VOTABLE><RESOURCE><TABLE><FIELD ID="row" name="No."/><FIELD ID="prefname" name="Object Name"/><FIELD ID="ra" name="RA"/><FIELD ID="dec" name="Dec"/><DATA><TABLEDATA><TR><TD>1</TD><TD>Messier 031</TD><TD>10.68479291667</TD><TD>41.269065</TD></TR><TR><TD>2</TD><TD>2CXO J004244.3+411608</TD><TD>10.6847549537511</TD><TD>41.2690004030859</TD></TR></TABLEDATA></DATA></TABLE></RESOURCE></VOTABLE>"#;
        let out = parse_ned_votable(body, 10);
        assert_eq!(out.len(), 2);
        assert!(
            out[0].starts_with("url https://ned.ipac.caltech.edu/byname?objname=Messier%20031")
        );
        assert!(out[0].contains("\tmain_id: Messier 031"));
        assert!(out[0].contains("\tra: 10.68479291667"));
        assert!(out[1].contains("\tmain_id: 2CXO J004244.3+411608"));
    }
}
