use crate::json;
use crate::net::{get, urlencode};

const ENDPOINT: &str = "https://api.materialsproject.org/materials/summary/";
const OPTIMADE: &str = "https://optimade.materialsproject.org/v1/structures";
const FIELDS: &str = "material_id,formula_pretty,band_gap,is_stable";

pub fn materialsproject_lines(query: &str, max: usize) -> Vec<String> {
    let Some(key) = crate::token::secret("MP_API_KEY") else {
        return optimade_lines(query, max, "OPTIMADE keyless");
    };
    let url = format!(
        "{}?formula={}&_fields={}&_limit={}",
        ENDPOINT,
        urlencode(query),
        FIELDS,
        max
    );
    let header = format!("X-API-KEY: {}", key);
    match get(&url, &["-H", &header], "40") {
        Some(f) => {
            let lines = materialsproject_from_fetch(&f, query);
            if f.status == Some(401) || f.status == Some(403) {
                let fallback = optimade_lines(query, max, "OPTIMADE keyless (MP key refused)");
                if fallback.iter().any(|l| l.starts_with("url ")) {
                    return fallback;
                }
            }
            lines
        }
        None => vec!["pending — no network".to_string()],
    }
}

fn optimade_url(filter: &str, max: usize) -> String {
    format!(
        "{}?page_limit={}&filter={}",
        OPTIMADE,
        max.clamp(1, 100),
        urlencode(filter)
    )
}

fn optimade_fetch(filter: &str, max: usize, query: &str, via: &str) -> Result<Vec<String>, String> {
    let url = optimade_url(filter, max);
    match get(&url, &["-H", "Accept: application/vnd.api+json"], "30") {
        Some(f) if f.status == Some(200) => {
            let out = parse_optimade(&f.body, max, via);
            if out.is_empty() {
                Ok(vec![format!(
                    "absent — materialsproject/OPTIMADE carries no entry: {}",
                    query
                )])
            } else {
                Ok(out)
            }
        }
        Some(f) => Err(f.status_text()),
        None => Err("no network".to_string()),
    }
}

fn optimade_lines(query: &str, max: usize, via: &str) -> Vec<String> {
    let clean = query.trim().replace('"', "");
    if clean.is_empty() {
        return vec!["usage — archive_search --materialsproject <formula>".to_string()];
    }
    let exact = format!("chemical_formula_reduced=\"{}\"", clean);
    match optimade_fetch(&exact, max, query, via) {
        Ok(lines) if lines.iter().any(|l| l.starts_with("url ")) => return lines,
        Ok(_) => {}
        Err(reason) => return vec![format!("pending — materialsproject OPTIMADE HTTP {reason}")],
    }
    let contains = format!("chemical_formula_descriptive CONTAINS \"{}\"", clean);
    match optimade_fetch(&contains, max, query, via) {
        Ok(lines) => lines,
        Err(reason) => vec![format!("pending — materialsproject OPTIMADE HTTP {reason}")],
    }
}

fn parse_optimade(body: &str, max: usize, via: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(v) = json::parse(body) else {
        return out;
    };
    let Some(data) = v.get("data").and_then(|d| d.as_arr()) else {
        return out;
    };
    for entry in data {
        let Some(id) = field(entry, "id") else {
            continue;
        };
        let mut line = format!("url https://next-gen.materialsproject.org/materials/{}", id);
        let Some(attrs) = entry.get("attributes") else {
            out.push(format!("{}\tvia: {}", line, via));
            continue;
        };
        if let Some(formula) = field(attrs, "chemical_formula_descriptive")
            .or_else(|| field(attrs, "chemical_formula_reduced"))
        {
            line.push_str(&format!("\tformula: {}", formula));
        }
        if let Some(elements) = attrs.get("elements").and_then(|e| e.as_arr()) {
            let names: Vec<&str> = elements.iter().filter_map(|x| x.as_str()).collect();
            if !names.is_empty() {
                line.push_str(&format!("\telements: {}", names.join(", ")));
            }
        }
        if let Some(sites) = attrs.get("nsites").and_then(|s| s.as_scalar_string()) {
            line.push_str(&format!("\tnsites: {}", sites));
        }
        line.push_str(&format!("\tvia: {}", via));
        out.push(line);
        if out.len() >= max {
            break;
        }
    }
    out
}

fn materialsproject_from_fetch(f: &crate::net::Fetch, query: &str) -> Vec<String> {
    match f.status {
        Some(200) => {
            let out = parse_materialsproject(&f.body);
            if out.is_empty() {
                vec![format!(
                    "absent — materialsproject carries no entry: {}",
                    query
                )]
            } else {
                out
            }
        }
        Some(400) => vec![format!(
            "absent — materialsproject needs a chemical formula (e.g. SiO2): {}",
            query
        )],
        Some(401) | Some(403) => vec![
            "pending — materialsproject refuses the key (HTTP 401/403); check MP_API_KEY"
                .to_string(),
        ],
        _ => vec![format!(
            "pending — materialsproject HTTP {}",
            f.status_text()
        )],
    }
}

fn field(v: &json::Json, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|f| f.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_materialsproject(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(v) = json::parse(body) else {
        return out;
    };
    let Some(data) = v.get("data").and_then(|d| d.as_arr()) else {
        return out;
    };
    for material in data {
        let Some(id) = field(material, "material_id") else {
            continue;
        };
        let mut line = format!("url https://next-gen.materialsproject.org/materials/{}", id);
        if let Some(formula) = field(material, "formula_pretty") {
            line.push_str(&format!("\tformula: {}", formula));
        }
        if let Some(gap) = material.get("band_gap").and_then(|g| g.as_scalar_string()) {
            line.push_str(&format!("\tband_gap: {}", gap));
        }
        if let Some(json::Json::Bool(stable)) = material.get("is_stable") {
            line.push_str(&format!("\tis_stable: {}", stable));
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_summary_fields() {
        let body = r#"{"data":[{"material_id":"mp-149","formula_pretty":"Si","band_gap":0.61,"is_stable":true}]}"#;
        assert_eq!(
            parse_materialsproject(body),
            vec!["url https://next-gen.materialsproject.org/materials/mp-149\tformula: Si\tband_gap: 0.61\tis_stable: true".to_string()]
        );
    }

    #[test]
    fn a_material_without_an_id_carries_nothing() {
        assert!(parse_materialsproject(r#"{"data":[{"formula_pretty":"Si"}]}"#).is_empty());
    }

    #[test]
    fn http_400_names_the_formula_requirement() {
        let f = crate::net::Fetch {
            status: Some(400),
            body: String::new(),
            raw: Vec::new(),
            retry_after: None,
            complete: true,
        };
        assert_eq!(
            materialsproject_from_fetch(&f, "solar wind"),
            vec![
                "absent — materialsproject needs a chemical formula (e.g. SiO2): solar wind"
                    .to_string()
            ]
        );
    }
}

#[cfg(test)]
mod optimade_tests {
    use super::*;

    #[test]
    fn reads_optimade_structures_without_a_key() {
        let body = r#"{"data":[{"id":"mp-165","type":"structures","attributes":{"chemical_formula_descriptive":"Si","elements":["Si"],"nsites":4,"nelements":1}}]}"#;
        assert_eq!(
            parse_optimade(body, 10, "OPTIMADE keyless"),
            vec!["url https://next-gen.materialsproject.org/materials/mp-165\tformula: Si\telements: Si\tnsites: 4\tvia: OPTIMADE keyless".to_string()]
        );
    }

    #[test]
    fn optimade_url_encodes_the_filter() {
        let url = optimade_url("chemical_formula_reduced=\"Si\"", 3);
        assert!(url.contains("page_limit=3"), "{url}");
        assert!(
            url.contains("filter=chemical_formula_reduced%3D%22Si%22"),
            "{url}"
        );
    }
}
