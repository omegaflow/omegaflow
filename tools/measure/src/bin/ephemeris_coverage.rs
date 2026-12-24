use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use omegaflow::archivar::{JsonVal, jpath_val, jstr, parse_json};

fn work_root() -> PathBuf {
    match std::env::var_os("OMEGAFLOW_WORK") {
        Some(w) => PathBuf::from(w),
        None => match std::env::var_os("HOME") {
            Some(h) => PathBuf::from(h).join("projects/omegaflow-work"),
            None => PathBuf::new(),
        },
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

struct Block {
    line: usize,
    keys: BTreeMap<String, String>,
}

impl Block {
    fn get(&self, key: &str) -> Option<&str> {
        self.keys.get(key).map(|s| s.as_str())
    }
}

fn parse_blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut current = Block {
        line: 0,
        keys: BTreeMap::new(),
    };
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        if line.is_empty() {
            if !current.keys.is_empty() {
                out.push(current);
            }
            current = Block {
                line: index + 2,
                keys: BTreeMap::new(),
            };
            continue;
        }
        if current.keys.is_empty() {
            current.line = index + 1;
        }
        if let Some((key, value)) = line.split_once(char::is_whitespace) {
            current
                .keys
                .insert(key.to_string(), value.trim().to_string());
        }
    }
    if !current.keys.is_empty() {
        out.push(current);
    }
    out
}

fn parse_span(text: &str) -> Option<(f64, f64)> {
    let (a, b) = text.split_once("..")?;
    let lo: f64 = a.trim().parse().ok()?;
    let hi: f64 = b.trim().parse().ok()?;
    if lo.is_finite() && hi.is_finite() && lo < hi {
        Some((lo, hi))
    } else {
        None
    }
}

fn has_null(value: &JsonVal) -> bool {
    match value {
        JsonVal::Null => true,
        JsonVal::Arr(items) => items.iter().any(has_null),
        JsonVal::Obj(map) => map.values().any(has_null),
        _ => false,
    }
}

struct Family {
    span: (f64, f64),
    distance: String,
}

fn distance_text(family: &JsonVal) -> String {
    let Some(diff) = jpath_val(family, "difference_to_de441") else {
        return "absent".to_string();
    };
    let mut parts = Vec::new();
    for key in ["median_m", "max_m"] {
        if let Some(value) = jpath_val(diff, key) {
            let text = match value {
                JsonVal::Num(v) => format!("{v}"),
                JsonVal::Obj(map) => {
                    let mut items: Vec<&String> = map.keys().collect();
                    items.sort();
                    items
                        .into_iter()
                        .filter_map(|k| match map.get(k) {
                            Some(JsonVal::Num(v)) => Some(format!("{k} {v}")),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                }
                _ => continue,
            };
            parts.push(format!("{key} {text} m"));
        }
    }
    if parts.is_empty() {
        "absent".to_string()
    } else {
        parts.join("; ")
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "usage: ephemeris_coverage [--register <phi/ephemerides.tsv>] [--coverage <coverage.json>]\n\
             \n\
             Prints per family the span, bodies, copies and refits, and the measured\n\
             distance. Exit 1 when a copy block has no coverage, when its span differs\n\
             from the family span, when a covered family has no block, or when the\n\
             measured distance carries a null."
        );
        return;
    }

    let register_path = match arg(&args, "--register") {
        Some(path) => PathBuf::from(path),
        None => work_root().join("phi/ephemerides.tsv"),
    };
    let coverage_path = match arg(&args, "--coverage") {
        Some(path) => PathBuf::from(path),
        None => work_root().join("research/ephemerides/coverage.json"),
    };

    let register = match std::fs::read_to_string(&register_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "ephemeris_coverage: {} reads not: {e}",
                register_path.display()
            );
            std::process::exit(2);
        }
    };
    let coverage_text = match std::fs::read_to_string(&coverage_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "ephemeris_coverage: {} reads not: {e}",
                coverage_path.display()
            );
            std::process::exit(2);
        }
    };
    let Some(coverage) = parse_json(&coverage_text) else {
        eprintln!(
            "ephemeris_coverage: {} is not JSON",
            coverage_path.display()
        );
        std::process::exit(2);
    };
    let Some(JsonVal::Arr(families)) = jpath_val(&coverage, "families") else {
        eprintln!(
            "ephemeris_coverage: {} carries no families",
            coverage_path.display()
        );
        std::process::exit(2);
    };

    let blocks = parse_blocks(&register);
    let mut covered: BTreeMap<String, Family> = BTreeMap::new();
    let mut violations: Vec<String> = Vec::new();

    for family in families {
        let Some(name) = jstr(family, "name") else {
            violations.push(format!("{}: a family has no name", coverage_path.display()));
            continue;
        };
        let Some(span) = jpath_val(family, "span_jd").and_then(|v| match v {
            JsonVal::Arr(items) if items.len() == 2 => {
                let lo = omegaflow::archivar::scalar_of(&items[0])?;
                let hi = omegaflow::archivar::scalar_of(&items[1])?;
                Some((lo, hi))
            }
            _ => None,
        }) else {
            violations.push(format!("{name}: no span_jd pair"));
            continue;
        };
        if let Some(diff) = jpath_val(family, "difference_to_de441")
            && has_null(diff)
        {
            violations.push(format!("{name}: measured distance carries a null"));
        }
        covered.insert(
            name,
            Family {
                span,
                distance: distance_text(family),
            },
        );
    }

    if covered.is_empty() {
        violations.push(format!("{} carries no family", coverage_path.display()));
    }

    let mut generations: BTreeSet<String> = BTreeSet::new();
    for block in &blocks {
        if let Some(generation) = block.get("generation") {
            generations.insert(generation.to_string());
        }
    }

    for (name, family) in &covered {
        let members: Vec<&Block> = blocks
            .iter()
            .filter(|b| b.get("generation") == Some(name.as_str()))
            .collect();
        if members.is_empty() {
            violations.push(format!(
                "{name}: covered family has no block in the register"
            ));
            continue;
        }
        let copies = members
            .iter()
            .filter(|b| b.get("format") == Some("ephemeris_slice"))
            .count();
        let refits = members.len() - copies;
        let mut bodies: Vec<String> = members
            .iter()
            .filter_map(|b| b.get("body"))
            .map(|s| s.to_string())
            .collect();
        bodies.sort();
        for block in &members {
            let body = match block.get("body") {
                Some(body) => body,
                None => "<no body>",
            };
            let Some(text) = block.get("coverage") else {
                violations.push(format!(
                    "{name} {body}: line {} carries no coverage",
                    block.line
                ));
                continue;
            };
            let Some(span) = parse_span(text) else {
                violations.push(format!(
                    "{name} {body}: line {} has an unreadable coverage \"{text}\"",
                    block.line
                ));
                continue;
            };
            if (span.0 - family.span.0).abs() > 1e-6 || (span.1 - family.span.1).abs() > 1e-6 {
                violations.push(format!(
                    "{name} {body}: line {} coverage {:.1}..{:.1} differs from the family span {:.1}..{:.1}",
                    block.line, span.0, span.1, family.span.0, family.span.1
                ));
            }
        }
        println!(
            "{name:<12} span {:.1}..{:.1}  bodies {}  copies {copies}  refits {refits}  distance {}",
            family.span.0,
            family.span.1,
            bodies.len(),
            family.distance
        );
    }

    for generation in &generations {
        if covered.contains_key(generation) {
            continue;
        }
        let copies = blocks
            .iter()
            .filter(|b| {
                b.get("generation") == Some(generation.as_str())
                    && b.get("format") == Some("ephemeris_slice")
            })
            .count();
        if copies > 0 {
            violations.push(format!(
                "{generation}: {copies} copy block(s) but no family in coverage.json"
            ));
        } else {
            println!("{generation:<12} outside the coverage register (no copy block)");
        }
    }

    if violations.is_empty() {
        println!(
            "ephemeris_coverage: {} families, {} copy blocks, no gap",
            covered.len(),
            blocks
                .iter()
                .filter(|b| b.get("format") == Some("ephemeris_slice"))
                .count()
        );
        return;
    }
    for violation in &violations {
        println!("ephemeris_coverage: {violation}");
    }
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_needs_two_ordered_numbers() {
        assert_eq!(
            parse_span("2396752.5..2506352.5"),
            Some((2396752.5, 2506352.5))
        );
        assert_eq!(parse_span("2506352.5..2396752.5"), None);
        assert_eq!(parse_span("2396752.5"), None);
    }

    #[test]
    fn a_null_inside_a_median_map_is_found() {
        let value = parse_json(r#"{"median_m":{"inner_planets":null,"jupiter":1.0}}"#).unwrap();
        assert!(has_null(&value));
        let clean = parse_json(r#"{"median_m":{"inner_planets":3.0}}"#).unwrap();
        assert!(!has_null(&clean));
    }

    #[test]
    fn blocks_split_on_blank_lines() {
        let text = "body sun 10\nformat ephemeris_slice\n\nbody moon 301\nformat ephemeris_slice\n";
        let blocks = parse_blocks(text);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].get("body"), Some("sun 10"));
        assert_eq!(blocks[1].line, 4);
    }
}
