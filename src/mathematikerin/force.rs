use crate::mathematikerin::channel::FIXED_CHANNELS;
use std::collections::HashMap;

pub fn force_id_of(name: &str) -> Option<u8> {
    FIXED_CHANNELS
        .iter()
        .position(|c| c.tag == name)
        .map(|i| i as u8)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QuantityKind {
    Mass = 0,
    Energy = 1,
    Area = 2,
    Scale = 3,
    Intensity = 4,
    Index = 5,
    Impedance = 6,
    Relative = 7,
    Geometry = 8,
    SourceParameter = 9,
}

pub fn quantity_kind_of(name: &str) -> Option<QuantityKind> {
    match name {
        "mass" => Some(QuantityKind::Mass),
        "energy" => Some(QuantityKind::Energy),
        "area" => Some(QuantityKind::Area),
        "scale" => Some(QuantityKind::Scale),
        "intensity" => Some(QuantityKind::Intensity),
        "index" => Some(QuantityKind::Index),
        "impedance" => Some(QuantityKind::Impedance),
        "relative" => Some(QuantityKind::Relative),
        "geometry" => Some(QuantityKind::Geometry),
        "source-parameter" => Some(QuantityKind::SourceParameter),
        _ => None,
    }
}

pub fn quantity_kind_name(kind: QuantityKind) -> &'static str {
    match kind {
        QuantityKind::Mass => "mass",
        QuantityKind::Energy => "energy",
        QuantityKind::Area => "area",
        QuantityKind::Scale => "scale",
        QuantityKind::Intensity => "intensity",
        QuantityKind::Index => "index",
        QuantityKind::Impedance => "impedance",
        QuantityKind::Relative => "relative",
        QuantityKind::Geometry => "geometry",
        QuantityKind::SourceParameter => "source-parameter",
    }
}

pub fn quantity_kind_id(kind: QuantityKind) -> u8 {
    kind as u8
}

pub fn force_name_of(id: u8) -> Option<&'static str> {
    FIXED_CHANNELS.get(id as usize).map(|c| c.tag)
}

pub fn kernel_id_for_force(force: u8) -> Option<u8> {
    let (kernel, _) = default_kernel_for(force_name_of(force)?)?;
    crate::archivar::extract::kernel_id_of(kernel)
}

pub fn force_opaque(id: u8) -> Option<bool> {
    match id {
        0 => Some(true),
        1 => Some(false),
        2 => Some(false),
        3 => Some(false),
        4 => Some(false),
        5 => Some(false),
        6 => Some(true),
        7 => Some(true),
        8 => Some(true),
        9 => Some(false),
        _ => None,
    }
}

pub fn default_kernel_for(force: &str) -> Option<(&'static str, &'static str)> {
    match force {
        "em" => Some(("inverse-square", "em")),
        "gravity" => Some(("inverse-square", "gravity")),
        "acoustic" => Some(("gaussian-inverse-square", "acoustic")),
        "seismic-body" => Some(("gaussian-inverse-square", "seismic-body")),
        "seismic-surface" => Some(("erfc", "seismic-surface")),
        "thermal" => Some(("exponential-decay", "thermal")),
        "diffusion" => Some(("gaussian-inverse-square", "diffusion")),
        "advective" => Some(("patch-levy", "advective")),
        "electric" => Some(("inverse-square", "electric")),
        "momentum" => Some(("gaussian-inverse-square", "momentum")),
        _ => None,
    }
}

pub struct TagWeight {
    pub weight: i32,
    pub force: Option<String>,
    pub tag: String,
    pub norm: String,
}

pub struct GateWeight {
    pub weight: i32,
    pub force: Option<u8>,
    pub matched: Vec<String>,
}

pub fn parse_library(content: &str) -> Vec<TagWeight> {
    let mut lib = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let mut it = t.split_whitespace();
        let weight = match it.next().and_then(|w| w.parse::<i32>().ok()) {
            Some(w) => w,
            None => continue,
        };
        let force = match it.next() {
            Some("-") | None => None,
            Some(f) => Some(f.to_string()),
        };
        let tag = it.collect::<Vec<_>>().join(" ");
        if tag.is_empty() {
            continue;
        }
        let norm = tag.to_lowercase().replace('-', " ");
        lib.push(TagWeight {
            weight,
            force,
            tag,
            norm,
        });
    }
    lib
}

fn netloc_matches(hay: &str, netloc: &str) -> bool {
    let lower = hay.to_lowercase();
    let nl = netloc.to_lowercase();
    let mut rest = lower.as_str();
    while let Some(pos) = rest.find(&nl) {
        let before_ok = pos == 0 || rest[..pos].ends_with("://");
        let tail = &rest[pos + nl.len()..];
        let after_ok = tail.is_empty()
            || tail.starts_with('/')
            || tail.starts_with(':')
            || tail.starts_with('?')
            || tail.starts_with('&')
            || tail.starts_with('#');
        if before_ok && after_ok {
            return true;
        }
        rest = &rest[pos + 1..];
    }
    false
}

fn tag_matches(hay: &str, tag: &str) -> bool {
    if tag.contains(' ') || tag.contains('_') {
        hay.contains(tag)
    } else if tag.contains('.') {
        netloc_matches(hay, tag)
    } else {
        hay.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w.eq_ignore_ascii_case(tag))
    }
}

pub struct WeighIndex {
    single: HashMap<String, Vec<usize>>,
    special: Vec<usize>,
}

pub fn build_weigh_index(library: &[TagWeight]) -> WeighIndex {
    let mut single: HashMap<String, Vec<usize>> = HashMap::new();
    let mut special: Vec<usize> = Vec::new();
    for (i, tw) in library.iter().enumerate() {
        if tw.norm.is_empty() {
            continue;
        }
        if tw.norm.contains(' ') || tw.norm.contains('_') || tw.norm.contains('.') {
            special.push(i);
        } else {
            single.entry(tw.norm.clone()).or_default().push(i);
        }
    }
    WeighIndex { single, special }
}

pub fn gate_weigh(text: &str, library: &[TagWeight]) -> GateWeight {
    let idx = build_weigh_index(library);
    gate_weigh_indexed(text, library, &idx)
}

pub fn gate_weigh_indexed(text: &str, library: &[TagWeight], idx: &WeighIndex) -> GateWeight {
    let t = text.to_lowercase().replace('-', " ");
    let mut hits: Vec<usize> = Vec::new();
    for w in t.split(|c: char| !c.is_ascii_alphanumeric()) {
        if w.is_empty() {
            continue;
        }
        if let Some(ixs) = idx.single.get(w) {
            hits.extend_from_slice(ixs);
        }
    }
    for &i in &idx.special {
        if tag_matches(&t, &library[i].norm) {
            hits.push(i);
        }
    }
    hits.sort_unstable();
    hits.dedup();
    let mut weight: i32 = 0;
    let mut matched: Vec<String> = Vec::new();
    let mut force_hits: Vec<(u8, i32)> = Vec::new();
    let mut has_position = false;
    for i in hits {
        let tw = &library[i];
        weight += tw.weight;
        matched.push(tw.tag.clone());
        if tw.weight > 0 && tw.force.is_none() {
            has_position = true;
        }
        if let Some(fname) = &tw.force
            && let Some(fid) = force_id_of(fname)
        {
            match force_hits.iter_mut().find(|(f, _)| *f == fid) {
                Some(hit) => hit.1 += tw.weight,
                None => force_hits.push((fid, tw.weight)),
            }
        }
    }
    if !has_position && weight > 0 {
        weight -= 16;
        matched.push("absent:position".to_string());
    }
    let force = force_hits
        .into_iter()
        .max_by_key(|(_, w)| *w)
        .map(|(f, _)| f);
    GateWeight {
        weight,
        force,
        matched,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_lib() -> Vec<TagWeight> {
        parse_library(
            "8 em Magnetic susceptibility\n-8 - Forecast\n4 - Station\n8 thermal sea_water_temperature\n",
        )
    }

    #[test]
    fn test_force_roundtrip() {
        for id in 0..10 {
            let name = force_name_of(id).unwrap();
            assert_eq!(force_id_of(name), Some(id));
        }
        assert_eq!(force_id_of("biotic"), None);
        assert_eq!(force_name_of(10), None);
    }

    #[test]
    fn test_relative_quantity_kind_roundtrip() {
        assert_eq!(quantity_kind_of("relative"), Some(QuantityKind::Relative));
        assert_eq!(quantity_kind_name(QuantityKind::Relative), "relative");
        assert_eq!(quantity_kind_id(QuantityKind::Relative), 7);
    }

    #[test]
    fn test_kernel_ids() {
        for id in 0..10 {
            let name = force_name_of(id).expect("force name");
            let (kernel, _) = default_kernel_for(name).expect("default kernel");
            assert_eq!(
                kernel_id_for_force(id),
                crate::archivar::extract::kernel_id_of(kernel),
                "kernel id for {name} disagrees with the registry"
            );
        }
        assert_eq!(kernel_id_for_force(10), None);
        assert_eq!(
            crate::archivar::extract::kernel_id_of("point"),
            Some(2),
            "the point/identity kernel occupies the free slot 2"
        );
    }

    #[test]
    fn field_model_tables_carry_only_declared_tokens() {
        let kernel_ok = |k: &str| crate::archivar::extract::kernel_id_of(k).is_some();
        let kind_ok = |f: &str| force_id_of(f).is_some() || quantity_kind_of(f).is_some();
        for line in include_str!("../../phi/field_model.tsv").lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let p: Vec<&str> = t.split('\t').collect();
            assert_eq!(p.len(), 3, "field_model row has 3 columns: {line}");
            assert!(
                kernel_ok(p[1]),
                "field_model carries undeclared kernel: {line}"
            );
            assert!(
                kind_ok(p[2]),
                "field_model carries undeclared force/kind: {line}"
            );
        }
        for line in include_str!("../../phi/field_model_definition.tsv").lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let p: Vec<&str> = t.split('\t').collect();
            assert!(
                p.len() >= 4,
                "field_model_definition row has four+ columns: {line}"
            );
            assert!(
                kernel_ok(p[2]),
                "field_model_definition carries undeclared kernel: {line}"
            );
            assert!(
                kind_ok(p[3]),
                "field_model_definition carries undeclared force/kind: {line}"
            );
        }
        for line in include_str!("../../phi/field_model_fold.tsv").lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let p: Vec<&str> = t.split('\t').collect();
            assert_eq!(p.len(), 8, "field_model_fold row has 8 columns: {line}");
            assert!(
                kernel_ok(p[4]),
                "field_model_fold carries undeclared kernel: {line}"
            );
            assert!(
                force_id_of(p[5]).is_some(),
                "field_model_fold carries undeclared force: {line}"
            );
            assert!(
                p[7].parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.0),
                "field_model_fold carries non-positive tau: {line}"
            );
        }
        for line in include_str!("../../phi/field_model_force.tsv").lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let p: Vec<&str> = t.split('\t').collect();
            assert_eq!(p.len(), 2, "field_model_force row has 2 columns: {line}");
            assert!(
                force_id_of(p[1]).is_some(),
                "field_model_force carries undeclared force: {line}"
            );
        }
    }

    #[test]
    fn kernel_riss_thermal_diffusion_advective() {
        let register = include_str!("../../phi/field_model_definition.tsv");
        let live_kernels = |force: &str| -> Vec<&str> {
            register
                .lines()
                .filter_map(|l| {
                    let p: Vec<&str> = l.split('\t').collect();
                    (p.len() >= 4 && p[3] == force).then_some(p[2])
                })
                .collect()
        };
        for (force, port_default) in [
            ("thermal", "exponential-decay"),
            ("diffusion", "gaussian-inverse-square"),
            ("advective", "patch-levy"),
        ] {
            assert_eq!(
                default_kernel_for(force).map(|(kernel, _)| kernel),
                Some(port_default),
                "port default for {force} moved — a decision, not a smoothing"
            );
            let live = live_kernels(force);
            assert!(!live.is_empty(), "live register carries no {force} line");
            assert!(
                live.iter().any(|kernel| *kernel != port_default),
                "the {force} riss is gone: every live line uses {port_default}; \
                 the register was smoothed — decide explicitly"
            );
        }
    }

    #[test]
    fn test_force_opacity() {
        assert_eq!(force_opaque(0), Some(true));
        assert_eq!(force_opaque(1), Some(false));
        assert_eq!(force_opaque(2), Some(false));
        assert_eq!(force_opaque(3), Some(false));
        assert_eq!(force_opaque(4), Some(false));
        assert_eq!(force_opaque(5), Some(false));
        assert_eq!(force_opaque(6), Some(true));
        assert_eq!(force_opaque(7), Some(true));
        assert_eq!(force_opaque(8), Some(true));
        assert_eq!(force_opaque(9), Some(false));
        assert_eq!(force_opaque(10), None);
    }

    #[test]
    fn test_library_parse() {
        let lib = sample_lib();
        assert_eq!(lib.len(), 4);
        assert_eq!(lib[0].tag, "Magnetic susceptibility");
        assert_eq!(lib[0].weight, 8);
        assert_eq!(lib[0].force.as_deref(), Some("em"));
        assert_eq!(lib[2].tag, "Station");
        assert_eq!(lib[2].force, None);
    }

    #[test]
    fn test_gate_force_and_absence() {
        let lib = sample_lib();
        let g = gate_weigh("Magnetic susceptibility record", &lib);
        assert_eq!(g.weight, -8);
        assert_eq!(g.force, Some(0));
        assert!(g.matched.iter().any(|m| m == "absent:position"));
    }

    #[test]
    fn test_gate_position_tag() {
        let lib = sample_lib();
        let g = gate_weigh("Station data sea_water_temperature", &lib);
        assert_eq!(g.weight, 12);
        assert_eq!(g.force, Some(7));
        assert!(!g.matched.iter().any(|m| m == "absent:position"));
    }

    #[test]
    fn test_gate_hyphen_normalization() {
        let lib = sample_lib();
        let g = gate_weigh("geospace/propagated-solar-wind-1-hour.json", &lib);
        assert_eq!(g.weight, 0);
        let lib2 = parse_library("8 em solar wind\n4 - station\n");
        let g2 = gate_weigh("station propagated-solar-wind.json", &lib2);
        assert_eq!(g2.weight, 12);
        assert_eq!(g2.force, Some(0));
        let g3 = gate_weigh("propagated-solar-wind.json", &lib2);
        assert_eq!(g3.weight, -8);
        assert!(g3.matched.iter().any(|m| m == "absent:position"));
    }

    #[test]
    fn test_netloc_boundary() {
        let lib = parse_library("4 - www.ndbc.noaa.gov\n");
        let g = gate_weigh("https://www.ndbc.noaa.gov/data/realtime2/42002.txt", &lib);
        assert_eq!(g.weight, 4);
        let g2 = gate_weigh("https://data.pmel.noaa.gov/x", &lib);
        assert_eq!(g2.weight, 0);
        let lib2 = parse_library("4 - ndbc.noaa.gov\n");
        let g3 = gate_weigh("https://www.ndbc.noaa.gov/x", &lib2);
        assert_eq!(g3.weight, 0);
        let g4 = gate_weigh("https://ndbc.noaa.gov/x", &lib2);
        assert_eq!(g4.weight, 4);
    }

    #[test]
    fn test_gate_mixed_decline() {
        let lib = sample_lib();
        let g = gate_weigh("Magnetic susceptibility Forecast", &lib);
        assert_eq!(g.weight, 0);
        assert_eq!(g.force, Some(0));
    }
}
