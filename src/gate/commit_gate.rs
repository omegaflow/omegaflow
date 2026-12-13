use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::archivar::parse::DeclineReason;
use crate::archivar::units::{allowed_units_for_force, normalize_unit};
use crate::force::force_id_of;
use crate::json::{JsonVal, jstr, parse_json};

pub const FORCE_NAMES: [&str; 9] = [
    "em",
    "gravity",
    "acoustic",
    "seismic-body",
    "seismic-surface",
    "thermal",
    "diffusion",
    "advective",
    "electric",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Home {
    English,
    German,
}

struct Vocab {
    single_path: Vec<String>,
    fabrication: Vec<(String, String)>,
    zero_fabrication: Vec<String>,
    state_claim: Vec<String>,
    serial_priority: Vec<String>,
    unstable_pointer: Vec<String>,
    line_routing: Vec<String>,
    routing_act_home: Vec<String>,
    german_chars: Vec<char>,
    german_function_words: Vec<String>,
    speculation: Vec<String>,
    forbidden: Vec<String>,
    pii: Vec<String>,
    template_slang: Vec<String>,
    zero_decl: Vec<String>,
    counter_slope: Vec<String>,
    measure_step_markers: Vec<String>,
    measure_step_due: Vec<String>,
    deferral_markers: Vec<String>,
    burn_open_absent: Vec<String>,
    consent_acts: Vec<(String, String)>,
    human_threshold: Vec<String>,
    registered_word: String,
    unit_tokens: Vec<String>,
    diagnostic_markers: Vec<String>,
    de_determiners: Vec<String>,
    de_works: Vec<String>,
    de_content_titles: Vec<String>,
    de_function_words: Vec<String>,
    en_function_words: Vec<String>,
    feedback: std::collections::HashMap<String, String>,
    #[cfg(test)]
    fixtures: std::collections::HashMap<String, String>,
}

fn vocab() -> &'static Vocab {
    static V: OnceLock<Vocab> = OnceLock::new();
    V.get_or_init(load_vocab)
}

fn str_list(json: &JsonVal, key: &str) -> Vec<String> {
    match json {
        JsonVal::Obj(map) => match map.get(key) {
            Some(JsonVal::Arr(items)) => items
                .iter()
                .filter_map(|v| match v {
                    JsonVal::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn str_value(json: &JsonVal, key: &str) -> String {
    match json {
        JsonVal::Obj(map) => match map.get(key) {
            Some(JsonVal::Str(s)) => s.clone(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

fn pair_list(json: &JsonVal, key: &str) -> Vec<(String, String)> {
    match json {
        JsonVal::Obj(map) => match map.get(key) {
            Some(JsonVal::Arr(items)) => items
                .iter()
                .filter_map(|v| match v {
                    JsonVal::Arr(pair) => {
                        let marker = pair.first().and_then(|x| match x {
                            JsonVal::Str(s) => Some(s.clone()),
                            _ => None,
                        });
                        let hint = pair.get(1).and_then(|x| match x {
                            JsonVal::Str(s) => Some(s.clone()),
                            _ => None,
                        });
                        match (marker, hint) {
                            (Some(m), Some(h)) => Some((m, h)),
                            _ => None,
                        }
                    }
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn load_vocab() -> Vocab {
    let raw = include_str!("commit_gate_vocab.json");
    let json = match parse_json(raw) {
        Some(j) => j,
        None => JsonVal::Null,
    };
    let german_chars: Vec<char> = str_list(&json, "german_chars")
        .iter()
        .flat_map(|s| s.chars())
        .collect();
    Vocab {
        single_path: str_list(&json, "single_path"),
        fabrication: pair_list(&json, "fabrication"),
        zero_fabrication: str_list(&json, "zero_fabrication"),
        state_claim: str_list(&json, "state_claim"),
        serial_priority: str_list(&json, "serial_priority"),
        unstable_pointer: str_list(&json, "unstable_pointer"),
        line_routing: str_list(&json, "line_routing"),
        routing_act_home: str_list(&json, "routing_act_home"),
        german_chars,
        german_function_words: str_list(&json, "german_function_words"),
        speculation: str_list(&json, "speculation"),
        forbidden: str_list(&json, "forbidden"),
        pii: str_list(&json, "pii"),
        template_slang: str_list(&json, "template_slang"),
        zero_decl: str_list(&json, "zero_decl"),
        counter_slope: str_list(&json, "counter_slope"),
        measure_step_markers: str_list(&json, "measure_step_markers"),
        measure_step_due: str_list(&json, "measure_step_due"),
        deferral_markers: str_list(&json, "deferral_markers"),
        burn_open_absent: str_list(&json, "burn_open_absent"),
        consent_acts: pair_list(&json, "consent_acts"),
        human_threshold: str_list(&json, "human_threshold"),
        registered_word: str_value(&json, "registered_word"),
        unit_tokens: str_list(&json, "unit_tokens"),
        diagnostic_markers: str_list(&json, "diagnostic_markers"),
        de_determiners: str_list(&json, "de_determiners"),
        de_works: str_list(&json, "de_works"),
        de_content_titles: str_list(&json, "de_content_titles"),
        de_function_words: str_list(&json, "de_function_words"),
        en_function_words: str_list(&json, "en_function_words"),
        feedback: map_list(&json, "feedback"),
        #[cfg(test)]
        fixtures: map_list(&json, "fixtures"),
    }
}

fn map_list(json: &JsonVal, key: &str) -> std::collections::HashMap<String, String> {
    match json {
        JsonVal::Obj(map) => match map.get(key) {
            Some(JsonVal::Obj(inner)) => inner
                .iter()
                .filter_map(|(k, v)| match v {
                    JsonVal::Str(s) => Some((k.clone(), s.clone())),
                    _ => None,
                })
                .collect(),
            _ => std::collections::HashMap::new(),
        },
        _ => std::collections::HashMap::new(),
    }
}

fn feedback(key: &str) -> &'static str {
    match vocab().feedback.get(key) {
        Some(s) => s.as_str(),
        None => "",
    }
}

fn classify_home(path: &str) -> Option<Home> {
    let lower = path.to_lowercase();
    if is_code_path(&lower) {
        return Some(Home::English);
    }
    if lower.contains("docs/paper/")
        || lower.contains("docs/reference/")
        || lower.ends_with("readme.md")
    {
        return Some(Home::English);
    }
    if lower.contains("docs/handover/")
        || lower.contains("docs/surveys/")
        || lower.contains("docs/projects/")
        || lower.contains("docs/blatt/")
    {
        return Some(Home::German);
    }
    if lower.contains("docs/concepts/") {
        return Some(if german_concept_title(&lower) {
            Home::German
        } else {
            Home::English
        });
    }
    None
}

fn german_concept_title(path: &str) -> bool {
    let v = vocab();
    let slug = match path.trim_end_matches(".md").rsplit('/').next() {
        Some(s) => s,
        None => path,
    };
    if v.de_works.iter().any(|w| w.as_str() == slug) {
        return true;
    }
    let token: &str = slug.split('-').next().unwrap_or("");
    if v.de_determiners.iter().any(|d| d.as_str() == token) {
        return true;
    }
    let mut parts = slug.split(['-', ' ']);
    if parts.any(|w| v.de_content_titles.iter().any(|d| d.as_str() == w)) {
        return true;
    }
    slug.chars().any(|c| v.german_chars.contains(&c))
}

fn is_code_path(path: &str) -> bool {
    path.ends_with(".rs")
        || path.ends_with(".js")
        || path.ends_with(".mjs")
        || path.ends_with(".wgsl")
        || path.ends_with(".sh")
        || path.ends_with(".toml")
        || path.ends_with(".yml")
        || path.ends_with(".yaml")
        || path.ends_with(".html")
        || path.ends_with(".φ")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    Hard,
    Soft,
}

#[derive(Clone, Debug)]
pub struct Verdict {
    pub severity: Severity,
    pub rule: String,
    pub line: usize,
    pub quote: String,
    pub feedback: String,
}

fn line_of(content: &str, byte_idx: usize) -> usize {
    let end = byte_idx.min(content.len());
    content.as_bytes()[..end]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

fn code_before_comment(line: &str) -> &str {
    match line.find("//") {
        Some(i) => &line[..i],
        None => line,
    }
}

fn raw_string_open(b: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut j = i;
    if j < b.len() && b[j] == b'b' {
        j += 1;
    }
    if j >= b.len() || b[j] != b'r' {
        return None;
    }
    j += 1;
    let mut hashes = 0usize;
    while j < b.len() && b[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j < b.len() && b[j] == b'"' {
        Some((j + 1, hashes))
    } else {
        None
    }
}

fn comment_lines(content: &str) -> Vec<(usize, usize)> {
    let b = content.as_bytes();
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    let mut line = 0usize;
    let mut line_start = 0usize;
    while i < b.len() {
        if b[i] == b'\n' {
            line += 1;
            line_start = i + 1;
            i += 1;
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            if i == 0 || b[i - 1] != b':' {
                out.push((line, i - line_start));
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            i += 2;
            continue;
        }
        if let Some((mut j, hashes)) = raw_string_open(b, i) {
            while j < b.len() {
                if b[j] == b'\n' {
                    line += 1;
                    line_start = j + 1;
                }
                if b[j] == b'"' {
                    let end = j + 1 + hashes;
                    if end <= b.len() && b[j + 1..end].iter().all(|&c| c == b'#') {
                        j = end;
                        break;
                    }
                }
                j += 1;
            }
            i = j.max(i + 1);
            continue;
        }
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() {
                    match b[i] {
                        b'\\' => {
                            if i + 1 < b.len() && b[i + 1] == b'\n' {
                                line += 1;
                                line_start = i + 2;
                            }
                            i += 2;
                        }
                        b'"' => {
                            i += 1;
                            break;
                        }
                        b'\n' => {
                            line += 1;
                            line_start = i + 1;
                            i += 1;
                        }
                        _ => i += 1,
                    }
                }
            }
            b'\'' => {
                let is_char = i + 2 < b.len() && (b[i + 2] == b'\'' || b[i + 1] == b'\\');
                if is_char {
                    i += 1;
                    while i < b.len() {
                        match b[i] {
                            b'\\' => i += 2,
                            b'\'' => {
                                i += 1;
                                break;
                            }
                            _ => i += 1,
                        }
                    }
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out
}

fn brace_delta(line: &str) -> i32 {
    let mut depth = 0i32;
    for ch in code_before_comment(line).chars() {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    depth
}

fn opens_test_region(line: &str) -> bool {
    let t = code_before_comment(line).trim();
    if t == "#[cfg(test)]" {
        return true;
    }
    let Some(rest) = t.strip_prefix("#[cfg(test)] ") else {
        return false;
    };
    let rest = rest.trim();
    if rest.contains('"') || rest.contains("r#") {
        return false;
    }
    rest.starts_with('{')
        || rest
            .strip_prefix("mod")
            .or_else(|| rest.strip_prefix("fn"))
            .is_some_and(|h| {
                h.is_empty() || h.starts_with(' ') || h.starts_with('\t') || h.starts_with('{')
            })
}

fn test_regions_stripped(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut in_test = false;
    let mut awaiting_open = false;
    let mut depth = 0i32;
    for raw in content.lines() {
        if in_test {
            depth += brace_delta(raw);
            if depth <= 0 {
                in_test = false;
                depth = 0;
            }
            out.push('\n');
            continue;
        }
        if awaiting_open {
            let trimmed = raw.trim_start();
            if trimmed.is_empty() || trimmed.starts_with("#[") {
                out.push('\n');
                continue;
            }
            awaiting_open = false;
            if raw.contains('{') {
                depth = brace_delta(raw);
                if depth > 0 {
                    in_test = true;
                } else {
                    depth = 0;
                }
                out.push('\n');
                continue;
            }
            out.push_str(raw);
            out.push('\n');
            continue;
        }
        if raw.trim_start().starts_with("//") {
            out.push_str(raw);
            out.push('\n');
            continue;
        }
        if opens_test_region(raw) {
            if raw.contains('{') {
                depth = brace_delta(raw);
                if depth > 0 {
                    in_test = true;
                } else {
                    depth = 0;
                }
            } else {
                awaiting_open = true;
            }
            out.push('\n');
            continue;
        }
        out.push_str(raw);
        out.push('\n');
    }
    out
}

pub fn is_test_file_path(path: &str) -> bool {
    if path.split('/').any(|seg| seg == "tests") {
        return true;
    }
    path.rsplit('/')
        .next()
        .is_some_and(|name| name.ends_with("tests.rs"))
}

#[derive(Clone, Debug)]
pub struct RegisterValue {
    pub anchor: String,
    pub value: f64,
    pub unit: String,
}

pub struct Gate {
    pub force_unit_pairs: HashSet<(String, String)>,
    pub noncanonical_pairs: Vec<(String, String)>,
    pub register: Vec<RegisterValue>,
    pub learned_rules: Vec<String>,
    pub ledger_path: String,
    pub session: String,
    pub violations: u64,
}

impl Gate {
    pub fn new(session: &str, ledger_path: &str) -> Gate {
        let mut g = Gate {
            force_unit_pairs: HashSet::new(),
            noncanonical_pairs: Vec::new(),
            register: Vec::new(),
            learned_rules: Vec::new(),
            ledger_path: ledger_path.to_string(),
            session: session.to_string(),
            violations: 0,
        };
        for (force, units) in canonical_pairs() {
            g.force_unit_pairs.insert((force, units));
        }
        g.load_ledger();
        g
    }

    pub fn learn_sources(&mut self, content: &str) {
        for line in content.lines() {
            let t = line.trim();
            if !t.starts_with("field") {
                continue;
            }
            let Some((force, nu)) = field_line_force_unit(t) else {
                continue;
            };
            if nu.is_empty() || nu == "1" {
                continue;
            }
            let pair = (force, nu);
            if self.force_unit_pairs.contains(&pair) {
                continue;
            }
            if !self.noncanonical_pairs.contains(&pair) {
                self.noncanonical_pairs.push(pair);
            }
        }
    }

    pub fn learn_register(&mut self, root: &str) {
        for dir in [
            "docs/paper",
            "docs/concepts",
            "docs/surveys",
            "docs/handover",
            "docs/blatt",
        ] {
            let path = format!("{}/{}", root, dir);
            let entries = match fs::read_dir(&path) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("md") {
                    continue;
                }
                if let Ok(text) = fs::read_to_string(&p) {
                    scan_register_values(&text, &vocab().unit_tokens, &mut self.register);
                }
            }
        }
    }

    pub fn load_ledger(&mut self) {
        let mut counts: Vec<(String, u64)> = Vec::new();
        if let Ok(text) = fs::read_to_string(&self.ledger_path) {
            for line in text.lines() {
                let rule = match line.split_once('|') {
                    Some((r, _)) => r.trim().to_lowercase(),
                    None => continue,
                };
                if rule.is_empty() {
                    continue;
                }
                match counts.iter_mut().find(|(r, _)| *r == rule) {
                    Some((_, c)) => *c += 1,
                    None => counts.push((rule, 1)),
                }
            }
        }
        for (rule, count) in counts {
            if count >= 3 {
                self.learned_rules.push(rule);
            }
        }
    }

    fn write_ledger(&self, rule: &str, quote: &str) {
        let clean = quote
            .chars()
            .map(|c| {
                if c == '|' || c == '\n' || c == '\r' {
                    ' '
                } else {
                    c
                }
            })
            .collect::<String>();
        let epoch = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_secs(),
            Err(_) => return,
        };
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.ledger_path)
        {
            let _ = writeln!(f, "{} | {} | {} | {}", rule, clean, epoch, self.session);
        }
    }

    pub fn record_violation(&mut self, rule: &str, quote: &str) {
        self.write_ledger(rule, quote);
        self.violations += 1;
    }

    pub fn record_note(&mut self, rule: &str, quote: &str) {
        self.write_ledger(rule, quote);
    }

    pub fn check_text(&mut self, text: &str) -> Option<Verdict> {
        self.check_pii(text)
            .or_else(|| self.find_speculation(text))
            .or_else(|| self.check_zero_fabrication(text))
            .or_else(|| self.check_force_unit(text))
            .or_else(|| self.find_learned(text))
            .or_else(|| self.check_register_numbers(text))
            .or_else(|| self.check_unbacked_claim(text))
            .or_else(|| self.check_state_claim(text))
            .or_else(|| self.check_serial_priority(text))
            .or_else(|| self.check_measure_step(text))
            .or_else(|| self.check_deferral(text))
    }

    pub fn check_input(&mut self, text: &str) -> Vec<Verdict> {
        let mut findings = Vec::new();
        for f in [
            self.check_pii(text),
            self.find_speculation(text),
            self.check_zero_fabrication(text),
            self.check_force_unit(text),
            self.find_learned(text),
            self.check_register_numbers(text),
            self.check_unbacked_claim(text),
            self.check_state_claim(text),
            self.check_serial_priority(text),
            self.check_measure_step(text),
            self.check_deferral(text),
            self.check_consent_act(text),
            self.check_human_threshold(text),
        ]
        .into_iter()
        .flatten()
        {
            findings.push(Verdict {
                severity: Severity::Soft,
                ..f
            });
            if findings.len() >= 8 {
                break;
            }
        }
        findings
    }

    fn find_speculation(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for spec in &vocab().speculation {
            if !word_present(&lower, spec) {
                continue;
            }
            let in_backticks = lower.contains(&format!("`{}`", spec));
            let in_quotes = lower.contains(&format!("\"{}\"", spec))
                || lower.contains(&format!("\u{201C}{}\u{201D}", spec));
            if in_backticks || in_quotes {
                continue;
            }
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "speculation".to_string(),
                line: 0,
                feedback: feedback("speculation").replacen("{word}", spec, 1),
                quote: clip(text, 80),
            });
        }
        None
    }

    fn find_learned(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for rule in &self.learned_rules {
            if lower.contains(rule.as_str()) {
                return Some(Verdict {
                    severity: Severity::Soft,
                    rule: "learned-rule".to_string(),
                    line: 0,
                    feedback: format!("the ledger has flagged \"{}\" three times before", rule),
                    quote: clip(text, 80),
                });
            }
        }
        None
    }

    fn check_unbacked_claim(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        let completion = [
            "fertig",
            "erledigt",
            "gelaufen",
            "abgeschlossen",
            "complete",
            "done",
            "verdict",
        ]
        .iter()
        .any(|w| word_present(&lower, w));
        if !completion {
            return None;
        }

        let anchored = ["src/", "tools/", "docs/", "archive/", "phi/"]
            .iter()
            .any(|p| lower.contains(p));
        if anchored {
            return None;
        }
        Some(Verdict {
            severity: Severity::Soft,
            rule: "unbacked-claim".to_string(),
            line: 0,
            feedback: "a completion claim needs an anchor: name the path (src/…, docs/…) that backs it in the tree — a commit SHA is not a measurement".to_string(),
            quote: clip(text, 80),
        })
    }

    fn check_state_claim(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for claim in &vocab().state_claim {
            let cl = claim.to_lowercase();
            if !lower.contains(&cl) {
                continue;
            }
            let in_backticks = lower.contains(&format!("`{}`", cl));
            let in_quotes = lower.contains(&format!("\"{}\"", cl))
                || lower.contains(&format!("\u{201C}{}\u{201D}", cl));
            if in_backticks || in_quotes {
                continue;
            }
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "state-claim".to_string(),
                line: 0,
                feedback: feedback("state_claim").to_string(),
                quote: clip(text, 90),
            });
        }
        None
    }

    fn check_serial_priority(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for phrase in &vocab().serial_priority {
            let pl = phrase.to_lowercase();
            if !lower.contains(&pl) {
                continue;
            }
            let in_backticks = lower.contains(&format!("`{}`", pl));
            let in_quotes = lower.contains(&format!("\"{}\"", pl))
                || lower.contains(&format!("\u{201C}{}\u{201D}", pl));
            if in_backticks || in_quotes {
                continue;
            }
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "serial-priority".to_string(),
                line: 0,
                feedback: feedback("serial_priority").to_string(),
                quote: clip(text, 90),
            });
        }
        None
    }

    fn check_measure_step(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        let v = vocab();
        for marker in &v.measure_step_markers {
            let ml = marker.to_lowercase();
            let mut search_from = 0;
            while search_from < lower.len() {
                let pos = match lower[search_from..].find(&ml) {
                    Some(p) => p,
                    None => break,
                };
                let start = search_from + pos;
                let win_start = char_back(&lower, start, 60);
                let mut win_end = (start + ml.len() + 120).min(lower.len());
                while win_end < lower.len() && !lower.is_char_boundary(win_end) {
                    win_end += 1;
                }
                let window = &lower[win_start..win_end];
                let declared = v.measure_step_due.iter().any(|d| word_present(window, d));
                if !declared {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "measure-step".to_string(),
                        line: 0,
                        feedback: "A = A: a step that names \"measure again\" carries no due date and no trigger — re-measuring the same state is not a measurement; name the due or the trigger".to_string(),
                        quote: clip(text, 80),
                    });
                }
                search_from = start + ml.len();
            }
        }
        None
    }

    fn check_deferral(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for marker in &vocab().deferral_markers {
            let ml = marker.to_lowercase();
            if !lower.contains(&ml) {
                continue;
            }
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "deferral".to_string(),
                line: 0,
                feedback: feedback("deferral").to_string(),
                quote: clip(text, 90),
            });
        }
        None
    }

    fn check_consent_act(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for (marker, act) in &vocab().consent_acts {
            if lower.contains(marker.as_str()) {
                return Some(Verdict {
                    severity: Severity::Soft,
                    rule: "consent-act".to_string(),
                    line: 0,
                    feedback: format!(
                        "the write path \"{}\" is a {} — writing at a third party needs the operator's per-act consent (mail send, account/API-key, application or data-rights request, submission, contract, payment, foreign-account deletion); {}",
                        marker,
                        act,
                        feedback("consent_act")
                    ),
                    quote: clip(text, 80),
                });
            }
        }
        None
    }

    fn check_human_threshold(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        let word = vocab().registered_word.to_lowercase();
        for marker in &vocab().human_threshold {
            let ml = marker.to_lowercase();
            if !lower.contains(&ml) {
                continue;
            }
            if lower.contains(&word) {
                continue;
            }
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "human-threshold".to_string(),
                line: 0,
                feedback: feedback("human_threshold").to_string(),
                quote: clip(text, 80),
            });
        }
        None
    }

    fn check_pii(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for marker in &vocab().pii {
            if lower.contains(marker.as_str()) {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "pii".to_string(),
                    line: 0,
                    feedback: feedback("pii").to_string(),
                    quote: clip(text, 90),
                });
            }
        }
        if let Some((start, end)) = home_path_hit(text) {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "pii".to_string(),
                line: line_of(text, start),
                feedback: feedback("pii").to_string(),
                quote: clip(&text[start..end], 90),
            });
        }
        if let Some((start, end)) = mac_address_hit(text) {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "pii".to_string(),
                line: line_of(text, start),
                feedback: feedback("pii").to_string(),
                quote: clip(&text[start..end], 90),
            });
        }
        if let Some((start, end)) = person_mailbox_hit(text) {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "pii".to_string(),
                line: line_of(text, start),
                feedback: feedback("pii").to_string(),
                quote: clip(&text[start..end], 90),
            });
        }
        None
    }

    fn check_zero_fabrication(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if !(bytes[i] as char).is_ascii_digit() {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && ((bytes[i] as char).is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let token = &text[start..i];
            let Ok(value) = token.parse::<f64>() else {
                continue;
            };
            if value != 0.0 {
                continue;
            }
            let tail = &lower[start..];
            let window: String = tail.chars().take(80).collect();
            let v = vocab();
            if v.zero_decl
                .iter()
                .any(|d| window.contains(d) || lower.contains(d))
                || v.counter_slope
                    .iter()
                    .any(|d| window.contains(&d.to_lowercase()))
            {
                continue;
            }
            if token.contains('.') {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "zero-fabrication".to_string(),
                    line: 0,
                    feedback:
                        "0 honored: the value 0.0 was spoken without a declaration (pending/absent). Fabrication suspected."
                            .to_string(),
                    quote: clip(text, 80),
                });
            }
            let mut j = i;
            while j < bytes.len() && (bytes[j] as char) == ' ' {
                j += 1;
            }
            for unit in &vocab().unit_tokens {
                let raw = unit.to_lowercase();
                let nu = normalize_unit(unit);
                if unit_match_at(&lower, j, &raw).is_some()
                    || (!nu.is_empty() && nu != raw && unit_match_at(&lower, j, &nu).is_some())
                {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "zero-fabrication".to_string(),
                        line: 0,
                        feedback: format!(
                            "0 honored: \"0 {}\" was spoken without a declaration (pending/absent). Fabrication suspected.",
                            unit
                        ),
                        quote: clip(text, 80),
                    });
                }
            }
        }
        None
    }

    fn check_force_unit(&self, text: &str) -> Option<Verdict> {
        let lower = text.to_lowercase();
        for force in FORCE_NAMES {
            if force == "em"
                && !lower.contains(" em ")
                && !lower.contains(" em,")
                && !lower.contains(" em:")
                && !lower.contains(" em.")
            {
                continue;
            }
            if !word_present(&lower, force) {
                continue;
            }
            for (pos, _) in lower.match_indices(force) {
                let window: String = lower[pos..].chars().take(70).collect();
                for unit in &vocab().unit_tokens {
                    let nu = normalize_unit(unit);
                    if nu.is_empty() {
                        continue;
                    }
                    if let Some(u_idx) = find_unit(&window, &nu) {
                        let span_start = pos;
                        let span_end = (pos + u_idx + nu.len()).min(lower.len());
                        let span: String = lower[span_start..span_end].to_string();
                        let pair = (force.to_string(), nu);
                        if self.force_unit_pairs.contains(&pair) {
                            continue;
                        }
                        return Some(Verdict {
                            severity: Severity::Hard,
                            rule: "force-unit-gate".to_string(),
                            line: 0,
                            feedback: format!(
                                "the force \"{}\" paired with the unit \"{}\" is not in the registry ({} carries its own units)",
                                force, unit, force
                            ),
                            quote: clip(&span, 80),
                        });
                    }
                }
            }
        }
        None
    }

    fn check_register_numbers(&self, text: &str) -> Option<Verdict> {
        for (num, unit, anchor) in scan_numbers_with_units(text, &vocab().unit_tokens) {
            let nu = normalize_unit(&unit);
            let same_unit: Vec<&RegisterValue> =
                self.register.iter().filter(|r| r.unit == nu).collect();
            if same_unit.is_empty() {
                continue;
            }
            let nearest = same_unit
                .iter()
                .min_by(|a, b| {
                    let da = (a.value - num).abs();
                    let db = (b.value - num).abs();
                    da.total_cmp(&db)
                })
                .copied();
            let Some(nearest) = nearest else { continue };
            if nearest.value.abs() > 1e-30 {
                let rel = (nearest.value - num).abs() / nearest.value.abs();
                if rel < 0.005 {
                    continue;
                }
            } else if (nearest.value - num).abs() < 1e-9 {
                continue;
            }
            let anchor_words: HashSet<&str> = anchor.split_whitespace().collect();
            for r in &same_unit {
                let rw: HashSet<&str> = r.anchor.split_whitespace().collect();
                let shared = anchor_words.intersection(&rw).count();
                if shared >= 2 {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "register-contradiction".to_string(),
                        line: 0,
                        feedback: format!(
                            "the number {} {} contradicts the registered measurement {} {} in the same context",
                            num, unit, r.value, r.unit
                        ),
                        quote: clip(text, 90),
                    });
                }
            }
            return Some(Verdict {
                severity: Severity::Soft,
                rule: "unverified-number".to_string(),
                line: 0,
                feedback: format!(
                    "the number {} {} stands in no register entry — pending, not proven",
                    num, unit
                ),
                quote: clip(text, 90),
            });
        }
        None
    }

    pub fn check_tool_call(&mut self, tool: &str, args_json: &str) -> Option<Verdict> {
        if tool == "bash" {
            let obj = parse_json(args_json)?;
            let command = jstr(&obj, "command")?;
            if let Some(v) = self.check_human_threshold(&command) {
                return Some(v);
            }
            return self.check_consent_act(&command);
        }
        if !matches!(tool, "edit" | "write" | "patch" | "multiedit") {
            return None;
        }
        let obj = parse_json(args_json)?;
        let path = jstr(&obj, "filePath")
            .or_else(|| jstr(&obj, "path"))
            .or_else(|| jstr(&obj, "file"));
        let path = path?;
        let content = jstr(&obj, "newString")
            .or_else(|| jstr(&obj, "content"))
            .or_else(|| jstr(&obj, "text"))
            .or_else(|| jstr(&obj, "file_text"));
        let content = content?;
        if let Some(v) = self.check_human_threshold(&content) {
            return Some(v);
        }
        if let Some(v) = self.check_pii(&content) {
            return Some(v);
        }
        let is_code = path.ends_with(".rs")
            || path.ends_with(".js")
            || path.ends_with(".wgsl")
            || path.ends_with(".sh")
            || path.ends_with(".toml")
            || path.ends_with(".yml")
            || path.ends_with(".html")
            || path.ends_with(".φ");
        let root_basename = path.trim_start_matches("./");
        let canonical_root_doc = root_basename.ends_with(".md")
            && !root_basename.contains('/')
            && root_basename != "AGENTS.md"
            && root_basename != "README.md"
            && root_basename != "SECURITY.md";
        if canonical_root_doc {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "canonical-doc-home".to_string(),
                line: 0,
                feedback: "a root-level markdown document is not a canonical home — the document lives under docs/; the root carries only AGENTS.md, README.md and code".to_string(),
                quote: clip(&path, 90),
            });
        }
        if let Some(v) = check_post_md(&path) {
            return Some(v);
        }
        if let Some(v) = check_phi_terms_admitted(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_register_directives(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_line_routing(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_routing_act_home(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_bindung_linie(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_pass_copy(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_bindung_foreign(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_word_register_origin(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_handover_dupe(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_addressed_origin(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_transport_token_absent(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_handover_burn(&path, &content) {
            return Some(v);
        }
        if let Some(v) = check_prior_work_unread(&path, &content) {
            return Some(v);
        }
        let lower_content = content.to_lowercase();
        for word in &vocab().single_path {
            if let Some(idx) = lower_content.find(word.as_str()) {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "single-path".to_string(),
                    line: line_of(&content, idx),
                    feedback: feedback("single_path").to_string(),
                    quote: clip(&content, 90),
                });
            }
        }
        if let Some((line_idx, pos)) = comment_lines(&content).into_iter().next() {
            let line = content.lines().nth(line_idx).unwrap_or("");
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "comment".to_string(),
                line: line_idx + 1,
                feedback: "code is self-documenting — comments are dead. Remove the line."
                    .to_string(),
                quote: clip(&line[pos..], 80),
            });
        }
        for (line_idx, line) in content.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("field")
                && let Some((force, unit)) = field_line_force_unit(t)
            {
                if let Some(id) = force_id_of(&force)
                    && unit == "1"
                    && !allowed_units_for_force(id).contains(&"1")
                {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "dimensionless-force".to_string(),
                        line: line_idx + 1,
                        feedback: feedback("dimensionless-force").to_string(),
                        quote: clip(t, 90),
                    });
                }
                if !unit.is_empty()
                    && unit != "1"
                    && !self
                        .force_unit_pairs
                        .contains(&(force.clone(), unit.clone()))
                {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "force-unit-gate".to_string(),
                        line: line_idx + 1,
                        feedback: format!(
                            "field line: the force \"{}\" with the unit \"{}\" is not in the registry",
                            force, unit
                        ),
                        quote: clip(t, 90),
                    });
                }
            }
        }
        if is_code && !is_test_file_path(&path) {
            let prod = test_regions_stripped(&content);
            let lower = prod.to_lowercase();
            let german_lower = strip_string_literals(&prod).to_lowercase();
            let v = vocab();
            let zf_idx = vocab()
                .zero_fabrication
                .iter()
                .filter_map(|m| prod.find(m.as_str()))
                .min();
            if let Some(idx) = zf_idx {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "zero-fabrication".to_string(),
                    line: line_of(&prod, idx),
                    feedback: feedback("zero_fabrication").to_string(),
                    quote: clip(&prod, 90),
                });
            }
            for (marker, hint) in &vocab().fabrication {
                if let Some(idx) = prod.find(marker.as_str()) {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "fabrication".to_string(),
                        line: line_of(&prod, idx),
                        feedback: hint.clone(),
                        quote: clip(&prod, 90),
                    });
                }
            }
            if path.starts_with("tools/")
                && path.contains("/src/bin/")
                && prod.contains("upload_release(")
            {
                let mut public = false;
                let mut rest = prod.as_str();
                while let Some(start) = rest.find('"') {
                    let after = &rest[start + 1..];
                    let Some(end) = after.find('"') else {
                        break;
                    };
                    if crate::archivar::cdn::tag_is_admitted(&after[..end]) {
                        public = true;
                        break;
                    }
                    rest = &after[end + 1..];
                }
                if public && !prod.contains("require_ci()") {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "compiler-without-require-ci".to_string(),
                        line: 1,
                        feedback: "a binary that compiles an admitted (CDN) source must carry require_ci() at the top of main — without it it runs locally, writes sources/ and never uploads; a LOCK source (no admitted tag) stays exempt".to_string(),
                        quote: clip(&prod, 90),
                    });
                }
            }
            let german_char_idx = v.german_chars.iter().find_map(|c| prod.find(*c));
            let german_word_idx = v
                .german_function_words
                .iter()
                .find_map(|w| word_index(&german_lower, w));
            if let Some(idx) = german_char_idx.or(german_word_idx) {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "german-in-code".to_string(),
                    line: line_of(&prod, idx),
                    feedback: "the code speaks English — German is the counter-slope of the register and the philosophy, not of code".to_string(),
                    quote: clip(&prod, 90),
                });
            }
            for word in &vocab().template_slang {
                if let Some(idx) = lower.find(word.as_str()) {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "template-slang".to_string(),
                        line: line_of(&prod, idx),
                        feedback: feedback("template_slang").to_string(),
                        quote: clip(&prod, 90),
                    });
                }
            }
            for marker in &vocab().diagnostic_markers {
                if let Some(idx) = prod.find(marker.as_str()) {
                    let start = idx + marker.len();
                    let rest = &prod[start..];
                    let msg: String = rest.chars().take(120).collect();
                    for bad in &vocab().forbidden {
                        if word_present(&msg.to_lowercase(), bad) {
                            return Some(Verdict {
                                severity: Severity::Hard,
                                rule: "forbidden-diagnostic".to_string(),
                                line: line_of(&prod, idx),
                                feedback: format!(
                                    "the diagnostic carries \"{}\" — diagnostics name what IS",
                                    bad
                                ),
                                quote: clip(&msg, 90),
                            });
                        }
                    }
                }
            }
        }
        if !is_code {
            if let Some(v) = self.check_state_claim(&content) {
                return Some(v);
            }
            if let Some(v) = self.check_serial_priority(&content) {
                return Some(v);
            }
            if path.ends_with(".md") {
                for marker in &vocab().unstable_pointer {
                    if let Some(idx) = content.find(marker.as_str()) {
                        return Some(Verdict {
                            severity: Severity::Hard,
                            rule: "unstable-pointer".to_string(),
                            line: line_of(&content, idx),
                            feedback: feedback("unstable_pointer").to_string(),
                            quote: clip(&content, 90),
                        });
                    }
                }
            }
            let prod = test_regions_stripped(&content);
            for (marker, hint) in &vocab().fabrication {
                if let Some(idx) = prod.find(marker.as_str()) {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "fabrication".to_string(),
                        line: line_of(&prod, idx),
                        feedback: hint.clone(),
                        quote: clip(&prod, 90),
                    });
                }
            }
            if let Some(home) = classify_home(&path)
                && let Some(verdict) = home_drift(&content, home)
            {
                return Some(verdict);
            }
        }
        None
    }
}

fn check_line_routing(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("docs/") && path.contains("/archiv/") {
        return None;
    }
    if path.contains("src/gate/") {
        return None;
    }
    let path_lower = path.to_lowercase();
    for marker in &vocab().line_routing {
        if path_lower.contains(marker.as_str()) {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "line-routing".to_string(),
                line: 0,
                feedback: feedback("line_routing").to_string(),
                quote: clip(path, 90),
            });
        }
    }
    let lower = content.to_lowercase();
    for marker in &vocab().line_routing {
        if let Some(idx) = lower.find(marker.as_str()) {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "line-routing".to_string(),
                line: line_of(content, idx),
                feedback: feedback("line_routing").to_string(),
                quote: clip(content, 90),
            });
        }
    }
    None
}

fn check_routing_act_home(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("docs/") && path.contains("/archiv/") {
        return None;
    }
    for (idx, line) in content.lines().enumerate() {
        let t = line.trim_start().to_lowercase();
        for marker in &vocab().routing_act_home {
            if t.starts_with(marker.as_str()) {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "routing-act-home".to_string(),
                    line: idx + 1,
                    feedback: feedback("routing_act_home").to_string(),
                    quote: clip(line, 90),
                });
            }
        }
    }
    None
}

fn admitted_terms(token: &str) -> bool {
    let t = token.trim();
    if t.is_empty() {
        return false;
    }
    static TABLE: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        include_str!("../archivar/licences.tsv")
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#')) 
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let term = parts.next()?.trim().to_ascii_lowercase();
                let verdict = parts.next()?.trim().to_ascii_lowercase();
                if term == "term" || term.is_empty() || verdict.is_empty() {
                    return None;
                }
                Some((term, verdict))
            })
            .collect()
    });
    let needle = t.to_ascii_lowercase();
    table.iter().any(|(term, verdict)| *term == needle && verdict == "admitted")
}

fn check_phi_terms_admitted(path: &str, content: &str) -> Option<Verdict> {
    let trimmed = path.trim_start_matches("./");
    if !trimmed.ends_with("phi/measurements.φ") {
        return None;
    }
    for (idx, line) in content.lines().enumerate() {
        let Some(rest) = line.strip_prefix("terms ") else {
            continue;
        };
        let token = rest.split_whitespace().next().unwrap_or("");
        if !admitted_terms(token) {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "phi-terms-unadmitted".to_string(),
                line: idx + 1,
                feedback: "an unadmitted licence token in phi/measurements.φ — src/archivar/licences.tsv is the one table: a token is admitted only with verdict admitted, everything else (no text, acknowledgement-only, no redistribution grant) is refused (measure the licence or remove the source)".to_string(),
                quote: clip(line, 90),
            });
        }
    }
    None
}

pub fn check_register_directives(path: &str, content: &str) -> Option<Verdict> {
    let trimmed = path.trim_start_matches("./");
    if trimmed == "bindend/schema.tsv" {
        for (idx, line) in content.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 4 {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "schema-row-short".to_string(),
                    line: idx + 1,
                    feedback: "a schema row is file, directive, norm name, arity. Four tab-separated fields, no exception.".to_string(),
                    quote: clip(line, 90),
                });
            }
            if parts[2].trim().is_empty() {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "schema-norm-absent".to_string(),
                    line: idx + 1,
                    feedback: "the third column is the norm name. A row without it is an undecided directive; a dash is the house form, an empty cell is not (bindend/sources.md 1h).".to_string(),
                    quote: clip(line, 90),
                });
            }
        }
        return None;
    }
    let Some(name) = trimmed
        .strip_prefix("phi/")
        .and_then(|rest| rest.strip_suffix(".tsv"))
    else {
        return None;
    };
    if !matches!(
        name,
        "measurements"
            | "delivery"
            | "instruments"
            | "stations"
            | "documents"
            | "derived"
            | "ephemerides"
    ) {
        return None;
    }
    let Ok(text) = std::fs::read_to_string("bindend/schema.tsv") else {
        return None;
    };
    let mut table: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let (Some(file), Some(directive)) = (parts.next(), parts.next()) else {
            continue;
        };
        let norm = parts.next().unwrap_or("");
        if file == name {
            table.insert(directive, norm.trim());
        }
    }
    if table.is_empty() {
        return None;
    }
    for (idx, line) in content.lines().enumerate() {
        let t = line.trim_start();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let head = t.split_whitespace().next().unwrap_or("");
        if let Some(norm) = table.get(head)
            && norm.is_empty()
        {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "register-directive-undecided".to_string(),
                line: idx + 1,
                feedback: "this directive has a schema row without a norm name; decide the term before the block enters the register (bindend/sources.md 1h).".to_string(),
                quote: clip(line, 90),
            });
        }
    }
    None
}

fn check_post_md(path: &str) -> Option<Verdict> {
    let trimmed = path.trim_start_matches("./");
    if trimmed != "docs/handover/post.md" {
        return None;
    }
    Some(Verdict {
        severity: Severity::Hard,
        rule: "post-md-resurrected".to_string(),
        line: 0,
        feedback: feedback("post-md-resurrected").to_string(),
        quote: clip(path, 90),
    })
}

pub fn handover_line_owner(path: &str) -> Option<String> {
    let raw = path.trim_start_matches("./");
    let idx = raw.rfind("handover/")?;
    let trimmed = &raw[idx + "handover/".len()..];
    let name = trimmed.rsplit('/').next()?;
    let stem = name.strip_suffix(".md")?;
    let rest = stem.strip_prefix("handover-")?;
    if rest.len() < 12 {
        return None;
    }
    if rest.as_bytes().get(10) != Some(&b'-') {
        return None;
    }
    let tail = &rest[11..];
    let folge_at = tail.rfind("-folge")?;
    let line = &tail[..folge_at];
    if line.is_empty() {
        return None;
    }
    Some(line.to_string())
}

fn bindung_linie_owner(line: &str) -> Option<String> {
    let t = line.trim_start();
    if !t.starts_with("- **") {
        return None;
    }
    let at = t.find("**Bindung:**")?;
    let after = t[at + "**Bindung:**".len()..].trim_start();
    let linie = after.strip_prefix("linie:")?;
    let owner: String = linie
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if owner.is_empty() { None } else { Some(owner) }
}

fn check_bindung_linie(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    let owner = handover_line_owner(path)?;
    for (idx, line) in content.lines().enumerate() {
        let Some(y) = bindung_linie_owner(line) else {
            continue;
        };
        if y != owner {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "bindung-linie-fremd".to_string(),
                line: idx + 1,
                feedback: feedback("bindung-linie-fremd").to_string(),
                quote: clip(line, 90),
            });
        }
    }
    None
}

fn head_sha_copy(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 4] != b"HEAD" {
            i += 1;
            continue;
        }
        let before_ok = i == 0 || !(bytes[i - 1] as char).is_ascii_alphanumeric();
        if !before_ok {
            i += 4;
            continue;
        }
        let mut j = i + 4;
        if j >= bytes.len() || (bytes[j] != b':' && bytes[j] != b' ') {
            i += 4;
            continue;
        }
        j += 1;
        while j < bytes.len() && !(bytes[j] as char).is_ascii_alphanumeric() {
            j += 1;
        }
        let start = j;
        while j < bytes.len() && (bytes[j] as char).is_ascii_hexdigit() {
            j += 1;
        }
        if (7..=40).contains(&(j - start)) {
            return true;
        }
        i += 4;
    }
    false
}

fn check_pass_copy(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    for (idx, line) in content.lines().enumerate() {
        if head_sha_copy(line) {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "pass-copy".to_string(),
                line: idx + 1,
                feedback: feedback("pass-copy").to_string(),
                quote: clip(line, 90),
            });
        }
    }
    None
}

fn bindung_foreign_value(line: &str) -> Option<&'static str> {
    let t = line.trim_start();
    if !t.starts_with("- **") {
        return None;
    }
    let at = t.find("**Bindung:**")?;
    let after = t[at + "**Bindung:**".len()..].trim_start();
    let value: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
        .collect();
    match value.as_str() {
        "operator" => Some("operator"),
        "dritter" => Some("dritter"),
        _ => None,
    }
}

fn check_bindung_foreign(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    for (idx, line) in content.lines().enumerate() {
        if bindung_foreign_value(line).is_some() {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "foreign-binding".to_string(),
                line: idx + 1,
                feedback: feedback("foreign-binding").to_string(),
                quote: clip(line, 90),
            });
        }
    }
    None
}

fn pipe_cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().to_string())
        .collect()
}

fn is_table_separator(line: &str) -> bool {
    let cells = pipe_cells(line);
    !cells.is_empty()
        && cells
            .iter()
            .all(|c| c.is_empty() || c.chars().all(|ch| ch == '-' || ch == ':'))
}

fn is_table_header(line: &str) -> bool {
    pipe_cells(line).iter().any(|c| {
        let l = c.to_lowercase();
        l == "wort" || l == "word" || l == "datum" || l == "date" || l == "quelle" || l == "source"
    })
}

fn is_word_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    if t.starts_with("- ") {
        return true;
    }
    t.contains('|') && !is_table_separator(t) && !is_table_header(t)
}

fn word_line_origin_ok(line: &str) -> bool {
    let cells = pipe_cells(line);
    cells.len() >= 3 && cells.last().map(|c| !c.trim().is_empty()).unwrap_or(false)
}

pub fn word_register_origin_violations(handover: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    let mut in_register = false;
    for (idx, line) in handover.lines().enumerate() {
        if is_h2_heading(line) {
            in_register = line.to_lowercase().contains("operator-wort-register");
            continue;
        }
        if !in_register || !is_word_line(line) {
            continue;
        }
        if !word_line_origin_ok(line) {
            out.push((
                idx + 1,
                "word-register-origin".to_string(),
                feedback("word-register-origin").to_string(),
            ));
        }
    }
    out
}

fn addressed_heading_line(line: &str) -> bool {
    let rest = match line.trim_start().strip_prefix("## ") {
        Some(r) => r,
        None => return false,
    };
    let rest = match rest.trim_start().strip_prefix("An ") {
        Some(r) => r,
        None => return false,
    };
    let token: String = rest
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    ["mountain", "river", "mycelium", "sensory", "future"]
        .iter()
        .any(|l| token.eq_ignore_ascii_case(l))
}

pub fn addressed_origin_violations(handover: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    let lines: Vec<&str> = handover.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        if !addressed_heading_line(lines[i]) {
            i += 1;
            continue;
        }
        let heading = i;
        let mut has_origin = false;
        let mut j = i + 1;
        while j < lines.len() && !is_h2_heading(lines[j]) {
            if lines[j].trim().to_lowercase().starts_with("origin:") {
                has_origin = true;
            }
            j += 1;
        }
        if !has_origin {
            out.push((
                heading + 1,
                "addressed-origin".to_string(),
                feedback("addressed-origin").to_string(),
            ));
        }
        i = j;
    }
    out
}

fn transport_token_present(entry: &str) -> bool {
    let mut rest = entry;
    while let Some(pos) = rest.find("xfer:") {
        let after = &rest[pos + "xfer:".len()..];
        let token: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if let Some(idx) = token.rfind('-') {
            let (name, num) = token.split_at(idx);
            let num = &num[1..];
            if !name.is_empty() && !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
        rest = after;
    }
    false
}

pub fn transport_token_absent_violations(handover: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    let lines: Vec<&str> = handover.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        if !addressed_heading_line(lines[i]) {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < lines.len() && !is_h2_heading(lines[end]) {
            end += 1;
        }
        let mut entry_start: Option<usize> = None;
        let mut idx = start;
        loop {
            let at_end = idx == end;
            let is_bullet = !at_end && lines[idx].starts_with("- ");
            if at_end || is_bullet {
                if let Some(es) = entry_start {
                    let body = lines[es..idx].join("\n");
                    if !transport_token_present(&body) {
                        out.push((
                            es + 1,
                            "transport-token-absent".to_string(),
                            feedback("transport-token-absent").to_string(),
                        ));
                    }
                }
                entry_start = if is_bullet { Some(idx) } else { None };
                if at_end {
                    break;
                }
            }
            idx += 1;
        }
        i = end;
    }
    out
}

pub fn handover_dupe_violations(handover: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    let mut in_section = false;
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, line) in handover.lines().enumerate() {
        if is_h2_heading(line) {
            let low = line.to_lowercase();
            in_section = low.contains("operator-wort-register") || low.contains("operator-queue");
            seen.clear();
            continue;
        }
        if !in_section {
            continue;
        }
        let t = line.trim();
        let is_entry = if t.starts_with("- ") {
            true
        } else {
            t.contains('|') && !is_table_separator(t) && !is_table_header(t)
        };
        if !is_entry {
            continue;
        }
        let key = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(first) = seen.get(&key) {
            out.push((
                idx + 1,
                "handover-dupe-entry".to_string(),
                format!(
                    "{} (first at line {})",
                    feedback("handover-dupe-entry"),
                    first
                ),
            ));
        } else {
            seen.insert(key, idx + 1);
        }
    }
    out
}

fn check_word_register_origin(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    let (line, rule, feedback_text) = word_register_origin_violations(content)
        .into_iter()
        .next()?;
    let quote = match content.lines().nth(line.saturating_sub(1)) {
        Some(s) => clip(s, 90),
        None => String::new(),
    };
    Some(Verdict {
        severity: Severity::Hard,
        rule,
        line,
        feedback: feedback_text,
        quote,
    })
}

fn check_handover_dupe(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    let (line, rule, feedback_text) = handover_dupe_violations(content).into_iter().next()?;
    let quote = match content.lines().nth(line.saturating_sub(1)) {
        Some(s) => clip(s, 90),
        None => String::new(),
    };
    Some(Verdict {
        severity: Severity::Hard,
        rule,
        line,
        feedback: feedback_text,
        quote,
    })
}

pub const BURN_CAP_USD: f64 = 0.15;
pub const BURN_CAP_HARD_USD: f64 = 0.5;

fn burn_token_pos(body: &str, token: &str) -> Option<usize> {
    let bytes = body.as_bytes();
    let mut i = 0;
    while i + token.len() <= bytes.len() {
        if body.get(i..i + token.len()) == Some(token) {
            let before_ok = i == 0 || !(bytes[i - 1] as char).is_ascii_alphanumeric();
            let after = i + token.len();
            let after_ok = after >= bytes.len() || !(bytes[after] as char).is_ascii_alphanumeric();
            if before_ok && after_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn burn_reason_after(body: &str, cap_pos: usize) -> bool {
    let rest = &body[cap_pos + "cap".len()..];
    for marker in ["Grund:", "reason:"] {
        if let Some(p) = rest.find(marker)
            && !rest[p + marker.len()..].trim().is_empty()
        {
            return true;
        }
    }
    false
}

pub fn check_handover_burn(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim_start();
        let body = if let Some(rest) = trimmed.strip_prefix("## Burn") {
            rest.trim_start_matches(':').trim()
        } else if let Some(rest) = trimmed.strip_prefix("**Burn:**") {
            rest.trim()
        } else {
            continue;
        };
        let mut open: Option<f64> = None;
        let mut close: Option<f64> = None;
        let mut cap: Option<f64> = None;
        for part in body.split('·') {
            let mut tokens = part.split_whitespace();
            match (tokens.next(), tokens.next()) {
                (Some("open"), Some(v)) => open = v.parse::<f64>().ok(),
                (Some("close"), Some(v)) => close = v.parse::<f64>().ok(),
                (Some("cap"), Some(v)) => cap = v.parse::<f64>().ok(),
                _ => {}
            }
        }
        let (Some(_open), Some(close_value)) = (open, close) else {
            let low = body.to_lowercase();
            if open.is_some()
                && vocab()
                    .burn_open_absent
                    .iter()
                    .any(|m| low.contains(m.as_str()))
            {
                return None;
            }
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "burn-line-absent".to_string(),
                line: idx + 1,
                feedback: feedback("burn-line-absent").to_string(),
                quote: clip(line, 90),
            });
        };
        if let Some(cap_value) = cap {
            let cap_pos = match burn_token_pos(body, "cap") {
                Some(p) => p,
                None => {
                    return Some(Verdict {
                        severity: Severity::Hard,
                        rule: "burn-line-absent".to_string(),
                        line: idx + 1,
                        feedback: feedback("burn-line-absent").to_string(),
                        quote: clip(line, 90),
                    });
                }
            };
            if !burn_reason_after(body, cap_pos) {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "burn-cap-unreasoned".to_string(),
                    line: idx + 1,
                    feedback: feedback("burn-cap-unreasoned").to_string(),
                    quote: clip(line, 90),
                });
            }
            if cap_value > BURN_CAP_HARD_USD {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "burn-cap-above-hard".to_string(),
                    line: idx + 1,
                    feedback: feedback("burn-cap-above-hard").to_string(),
                    quote: clip(line, 90),
                });
            }
            let effective_cap = cap_value;
            if close_value > effective_cap {
                return Some(Verdict {
                    severity: Severity::Hard,
                    rule: "burn-over-cap".to_string(),
                    line: idx + 1,
                    feedback: feedback("burn-over-cap").to_string(),
                    quote: format!("close {close_value} > {effective_cap}"),
                });
            }
            return None;
        }
        if burn_token_pos(body, "cap").is_some() {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "burn-line-absent".to_string(),
                line: idx + 1,
                feedback: feedback("burn-line-absent").to_string(),
                quote: clip(line, 90),
            });
        }
        if close_value > BURN_CAP_USD {
            return Some(Verdict {
                severity: Severity::Hard,
                rule: "burn-over-cap".to_string(),
                line: idx + 1,
                feedback: feedback("burn-over-cap").to_string(),
                quote: format!("close {close_value} > {BURN_CAP_USD}"),
            });
        }
        return None;
    }
    Some(Verdict {
        severity: Severity::Hard,
        rule: "burn-line-absent".to_string(),
        line: 0,
        feedback: feedback("burn-line-absent").to_string(),
        quote: clip(path, 90),
    })
}

fn check_addressed_origin(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    let (line, rule, feedback_text) = addressed_origin_violations(content).into_iter().next()?;
    let quote = match content.lines().nth(line.saturating_sub(1)) {
        Some(s) => clip(s, 90),
        None => String::new(),
    };
    Some(Verdict {
        severity: Severity::Hard,
        rule,
        line,
        feedback: feedback_text,
        quote,
    })
}

fn check_transport_token_absent(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    let (line, rule, feedback_text) = transport_token_absent_violations(content)
        .into_iter()
        .next()?;
    let quote = match content.lines().nth(line.saturating_sub(1)) {
        Some(s) => clip(s, 90),
        None => String::new(),
    };
    Some(Verdict {
        severity: Severity::Hard,
        rule,
        line,
        feedback: feedback_text,
        quote,
    })
}

fn check_prior_work_unread(path: &str, content: &str) -> Option<Verdict> {
    if path.contains("/archiv/") {
        return None;
    }
    handover_line_owner(path)?;
    let (line, rule) = prior_work_unread_violations(content).into_iter().next()?;
    let quote = match content.lines().nth(line.saturating_sub(1)) {
        Some(s) => clip(s, 90),
        None => String::new(),
    };
    Some(Verdict {
        severity: Severity::Hard,
        rule,
        line,
        feedback: feedback("prior-work-unread").to_string(),
        quote,
    })
}

fn prior_work_unread_violations(handover: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (idx, line) in handover.lines().enumerate() {
        if !line.contains("state/") {
            continue;
        }
        if !has_byte_size(line) {
            continue;
        }
        let low = line.to_lowercase();
        if low.contains("measured") || low.contains("gemessen") {
            continue;
        }
        out.push((idx + 1, "prior-work-unread".to_string()));
    }
    out
}

fn has_byte_size(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut last_digit = i;
        while j < bytes.len() {
            let c = bytes[j];
            if c.is_ascii_digit() {
                last_digit = j;
                j += 1;
            } else if (c == b' ' || c == b'_')
                && j + 1 < bytes.len()
                && bytes[j + 1].is_ascii_digit()
            {
                j += 1;
            } else {
                break;
            }
        }
        let mut m = last_digit + 1;
        while m < bytes.len() && (bytes[m] == b' ' || bytes[m] == b'\t') {
            m += 1;
        }
        if m < bytes.len()
            && bytes[m] == b'B'
            && m > last_digit
            && (m + 1 >= bytes.len() || !bytes[m + 1].is_ascii_alphanumeric())
        {
            return true;
        }
        i = j.max(last_digit + 1);
    }
    false
}

fn is_open_heading(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix("## ") else {
        return false;
    };
    let rest = rest.trim_start();
    let low = rest.to_ascii_lowercase();
    low.starts_with("offen")
        && low["offen".len()..]
            .chars()
            .next()
            .map(|c| !c.is_alphanumeric())
            .unwrap_or(true)
}

fn is_h2_heading(line: &str) -> bool {
    line.trim_start().starts_with("## ")
}

fn is_point_heading(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("### ") || t.starts_with("#### ")
}

fn field_value(block: &[&str], field: &str) -> Option<String> {
    let marker = format!("**{}:**", field);
    for line in block {
        let t = line.trim();
        if let Some(at) = t.find(&marker) {
            let after = &t[at + marker.len()..];
            let end = after.find("**").unwrap_or(after.len());
            let value = after[..end].trim().trim_end_matches('|').trim();
            return Some(value.to_string());
        }
    }
    None
}

fn has_iso_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 10 <= bytes.len() {
        if bytes[i].is_ascii_digit()
            && bytes[i + 1].is_ascii_digit()
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
            && bytes[i + 4] == b'-'
            && bytes[i + 5].is_ascii_digit()
            && bytes[i + 6].is_ascii_digit()
            && bytes[i + 7] == b'-'
            && bytes[i + 8].is_ascii_digit()
            && bytes[i + 9].is_ascii_digit()
        {
            return true;
        }
        i += 1;
    }
    false
}

fn trigger_has_proof(trigger: &str) -> bool {
    let lower = trigger.to_lowercase();
    if has_iso_date(trigger) {
        return true;
    }
    if lower.contains("termin:") {
        return true;
    }
    if lower.contains("wort") {
        return true;
    }
    for token in ["mail", "lauf", "run", "asset", "release", "head"] {
        if word_present(&lower, token) {
            return true;
        }
    }
    trigger.contains('`')
}

fn has_register_key(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '#'
            && i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_alphanumeric()
            && chars[i + 1].is_alphanumeric()
        {
            return true;
        }
    }
    false
}

fn has_40hex_sha(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_hexdigit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_hexdigit() {
                i += 1;
            }
            if i - start == 40 {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

fn has_befund(block: &[&str]) -> bool {
    let lower = block.join("\n").to_lowercase();
    if lower.contains("(gemessen") || lower.contains("descoped mit befund") {
        return true;
    }
    block
        .iter()
        .any(|l| l.contains('→') || has_register_key(l) || has_40hex_sha(l))
}

fn field_text(block: &[&str], name: &str) -> String {
    match field_value(block, name) {
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

pub fn status_proof_violations(handover: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    let lines: Vec<&str> = handover.lines().collect();
    let Some(start) = lines.iter().position(|l| is_open_heading(l)) else {
        return out;
    };
    let end = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .find(|(_, l)| is_h2_heading(l))
        .map(|(i, _)| i)
        .unwrap_or(lines.len());
    let mut i = start + 1;
    while i < end {
        if !is_point_heading(lines[i]) {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < end && !is_point_heading(lines[j]) {
            j += 1;
        }
        let block = &lines[i + 1..j];
        if let Some(status) = field_value(block, "Status") {
            check_status_proof(block, &status, i + 1, &mut out);
        }
        i = j;
    }
    out
}

fn check_status_proof(
    block: &[&str],
    status: &str,
    line: usize,
    out: &mut Vec<(usize, String, String)>,
) {
    let lower = status.to_lowercase();
    if lower.starts_with("wartend") {
        let trigger = field_text(block, "Trigger");
        if !trigger_has_proof(&trigger) {
            out.push((
                line,
                "wartend-ohne-trigger-beleg".to_string(),
                feedback("wartend-ohne-trigger-beleg").to_string(),
            ));
        }
    }
    if lower == "blockiert" {
        let blockade = field_text(block, "Blockade");
        let b = blockade.trim();
        if b.is_empty() || b.to_lowercase().contains("keine") {
            out.push((
                line,
                "blockade-keine".to_string(),
                feedback("blockade-keine").to_string(),
            ));
        }
    }
    if lower.starts_with("operator-gebunden") {
        let trigger = field_text(block, "Trigger");
        let has_wort_trigger = trigger.to_lowercase().contains("wort");
        let has_wort_field = field_value(block, "Wort").is_some();
        if !has_wort_trigger && !has_wort_field {
            out.push((
                line,
                "akt-ohne-wort-trigger".to_string(),
                feedback("akt-ohne-wort-trigger").to_string(),
            ));
        }
    }
    if lower.starts_with("termin") {
        let trigger = field_text(block, "Trigger");
        let bindung = field_text(block, "Bindung");
        if !has_iso_date(&trigger) && !has_iso_date(&bindung) {
            out.push((
                line,
                "termin-ohne-datum".to_string(),
                feedback("termin-ohne-datum").to_string(),
            ));
        }
    }
    if lower == "descoped" && !has_befund(block) {
        out.push((
            line,
            "descoped-ohne-befund".to_string(),
            feedback("descoped-ohne-befund").to_string(),
        ));
    }
    if let Some(lage) = field_value(block, "Lage")
        && !lage.contains("(gemessen")
    {
        out.push((
            line,
            "lage-unstamped".to_string(),
            "the Lage carries no measurement stamp — name (gemessen <date/time> via <tool/source>)"
                .to_string(),
        ));
    }
}

pub fn ereignis_folge_violations(
    ereignisse: &str,
    wartend: Option<&str>,
    blocked: Option<&str>,
    session: Option<&str>,
) -> Vec<(usize, String, String)> {
    let Some(session) = session else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, line) in ereignisse.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = t.split('|').map(str::trim).collect();
        let Some(klasse) = fields.get(3) else {
            continue;
        };
        if *klasse != "account" && *klasse != "send" {
            continue;
        }
        let ereignis_session = fields.get(1).copied().unwrap_or("");
        if ereignis_session != session {
            continue;
        }
        let gegenstand = match fields.get(4) {
            Some(g) if !g.is_empty() => *g,
            _ => {
                out.push((
                    idx + 1,
                    "ereignis-ohne-gegenstand".to_string(),
                    feedback("ereignis-ohne-gegenstand").to_string(),
                ));
                continue;
            }
        };
        if !register_carries(wartend, gegenstand) && !register_carries(blocked, gegenstand) {
            out.push((
                idx + 1,
                "ereignis-ohne-folge".to_string(),
                feedback("ereignis-ohne-folge").to_string(),
            ));
        }
    }
    out
}

fn register_carries(text: Option<&str>, token: &str) -> bool {
    let Some(text) = text else {
        return false;
    };
    let needle = token.to_lowercase();
    text.lines().any(|line| {
        let t = line.trim();
        !t.is_empty() && !t.starts_with('#') && t.to_lowercase().contains(&needle)
    })
}

pub fn canon_diff(tracked: &[String], declared: &[String]) -> (Vec<String>, Vec<String>) {
    let tracked_set: HashSet<&str> = tracked.iter().map(String::as_str).collect();
    let declared_set: HashSet<&str> = declared.iter().map(String::as_str).collect();
    let mut tracked_not_declared: Vec<String> = tracked
        .iter()
        .filter(|p| !declared_set.contains(p.as_str()))
        .cloned()
        .collect();
    tracked_not_declared.sort();
    tracked_not_declared.dedup();
    let mut declared_not_tracked: Vec<String> = declared
        .iter()
        .filter(|p| !tracked_set.contains(p.as_str()))
        .cloned()
        .collect();
    declared_not_tracked.sort();
    declared_not_tracked.dedup();
    (tracked_not_declared, declared_not_tracked)
}

fn register_list() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string("phi/classes.txt") {
        for line in text.lines() {
            let l = line.trim();
            if !l.is_empty() && !l.starts_with('#') {
                out.push(l.to_string());
            }
        }
    }
    out
}

pub fn declared_canon() -> Vec<String> {
    register_list()
}

pub const PHI_NOTE_MAX: usize = 256;

pub fn prose_violation(line: &str) -> Option<&'static str> {
    if line.starts_with("note ") && line.chars().count() > PHI_NOTE_MAX {
        return Some("phi-note-length");
    }
    if line.starts_with('#') {
        return Some("phi-register-comment");
    }
    None
}

pub fn prose_violation_for(path: &str, line: &str) -> Option<&'static str> {
    if path != "phi/measurements.φ" {
        return None;
    }
    if path == "phi/measurements.φ" && (line == "note" || line.starts_with("note ")) {
        return Some("phi-sources-note");
    }
    if path == "phi/measurements.φ" {
        let trimmed = line.trim();
        if trimmed == "decline" || trimmed.starts_with("decline ") {
            let mut parts = trimmed.split_whitespace();
            parts.next();
            let valid = matches!(
                (parts.next(), parts.next()),
                (Some(token), Some(url))
                    if DeclineReason::parse(token).is_some() && !url.is_empty()
            );
            if !valid {
                return Some("phi-sources-decline-token");
            }
        }
    }
    prose_violation(line)
}

const BODY_DATA_NETLOCS: [&str; 3] = ["openneuro.org", "physionet.org", "ieeg.org"];

pub fn unbacked_mirror_violations(added: &[&str]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < added.len() {
        if !added[i].starts_with("url ")
            || !added[i].contains("github.com/omegaflow/sources/releases/download/")
        {
            i += 1;
            continue;
        }
        let body_data = BODY_DATA_NETLOCS.iter().any(|n| added[i].contains(n));
        let mut has_basis = false;
        let mut has_terms = false;
        let mut j = i + 1;
        while j < added.len() {
            let line = added[j];
            if line.is_empty() || line.starts_with("url ") {
                break;
            }
            if line.starts_with("origin ") {
                has_basis = true;
            }
            if line.starts_with("terms ") {
                has_basis = true;
                has_terms = true;
            }
            j += 1;
        }
        if !has_basis || (body_data && !has_terms) {
            out.push((i + 1, feedback("unbacked_mirror").to_string()));
        }
        i += 1;
    }
    out
}

pub fn ingest_terms_absent_violations(added: &[&str], delivery: Option<&str>) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < added.len() {
        if !added[i].starts_with("url ") {
            i += 1;
            continue;
        }
        let mut ingest = false;
        let mut has_terms = false;
        let mut url: Option<&str> = None;
        let mut sha: Option<&str> = None;
        let mut j = i;
        while j < added.len() {
            let line = added[j];
            if j > i && line.starts_with("url ") {
                break;
            }
            if let Some(rest) = line.strip_prefix("url ") {
                url = Some(rest.trim());
            }
            if let Some(rest) = line.strip_prefix("sha256 ") {
                sha = Some(rest.trim());
            }
            if line.starts_with("terms ") {
                has_terms = true;
            }
            if line.starts_with("format ")
                || line.starts_with("field ")
                || line.starts_with("map ")
                || line.starts_with("fold ")
                || line.starts_with("hapi ")
            {
                ingest = true;
            }
            j += 1;
        }
        if ingest && !has_terms && !delivery_covers(delivery, url, sha) {
            out.push((i + 1, feedback("ingest-terms-absent").to_string()));
        }
        i += 1;
    }
    out
}

fn delivery_covers(delivery: Option<&str>, url: Option<&str>, sha: Option<&str>) -> bool {
    let Some(delivery) = delivery else {
        return false;
    };
    for block in delivery.split("\n\n") {
        if !block.lines().any(|line| line.starts_with("terms ")) {
            continue;
        }
        if let Some(url) = url
            && block.lines().any(|line| line.trim() == format!("url {url}"))
        {
            return true;
        }
        if let Some(sha) = sha
            && block.lines().any(|line| line.trim() == format!("sha256 {sha}"))
        {
            return true;
        }
    }
    false
}

pub const DOC_OPEN_MARKERS: [&str; 11] = [
    "offen",
    "pending",
    "wartet",
    "ausstehend",
    "n\u{e4}chster schritt",
    "n\u{e4}chsten schritt",
    "naechster schritt",
    "naechsten schritt",
    "wiedervorlage",
    "blocked",
    "request-only",
];

fn strip_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_code = false;
    for ch in line.chars() {
        if ch == '`' {
            in_code = !in_code;
        } else if !in_code {
            out.push(ch);
        }
    }
    out
}

fn marker_in_status_context(lower: &str, marker: &str) -> bool {
    lower.match_indices(marker).any(|(idx, _)| {
        let before = lower[..idx].trim_end();
        let mut after = &lower[idx + marker.len()..];
        if marker == "offen" {
            for suffix in ["er", "es", "en", "em", "e"] {
                if let Some(rest) = after.strip_prefix(suffix) {
                    after = rest;
                    break;
                }
            }
        }
        let starts_clean =
            before.is_empty() || before.chars().last().is_some_and(|c| !c.is_alphanumeric());
        let ends_clean =
            after.is_empty() || after.chars().next().is_some_and(|c| !c.is_alphanumeric());
        starts_clean && ends_clean
    })
}

pub fn doc_open_marker_line(line: &str) -> bool {
    let lower = strip_inline_code(line).to_lowercase();
    DOC_OPEN_MARKERS
        .iter()
        .any(|m| marker_in_status_context(&lower, m))
}

pub fn register_classes() -> Vec<String> {
    register_list()
}

pub fn home_of(path: &str) -> Option<&'static str> {
    match classify_home(path) {
        Some(Home::German) => Some("deutsch"),
        Some(Home::English) => Some("englisch"),
        None => None,
    }
}

pub fn scan_home(path: &str, content: &str) -> Option<Verdict> {
    let home = classify_home(path)?;
    home_drift(content, home)
}

fn home_drift(content: &str, home: Home) -> Option<Verdict> {
    let body = strip_code_blocks(content);
    let de = count_words(&body, &vocab().de_function_words);
    let en = count_words(&body, &vocab().en_function_words);
    let floor = 4usize;
    match home {
        Home::German => {
            if en >= floor && en > de {
                Some(Verdict {
                    severity: Severity::Hard,
                    rule: "english-in-german".to_string(),
                    line: 0,
                    feedback: "this document lives in a German home (register, handover, philosophy) — English-dominant prose is drift, not the measurement".to_string(),
                    quote: clip(&body, 90),
                })
            } else {
                None
            }
        }
        Home::English => {
            if de >= floor && de > en {
                Some(Verdict {
                    severity: Severity::Hard,
                    rule: "german-in-english".to_string(),
                    line: 0,
                    feedback: "this document lives in an English home (code, paper, spec) — German-dominant prose is drift, not the measurement".to_string(),
                    quote: clip(&body, 90),
                })
            } else {
                None
            }
        }
    }
}

fn strip_code_blocks(content: &str) -> String {
    let mut out = String::new();
    let mut in_fence = false;
    for line in content.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn count_words(hay: &str, words: &[String]) -> usize {
    let lower = hay.to_lowercase();
    let mut n = 0;
    for w in words {
        if word_present(&lower, w) {
            n += 1;
        }
    }
    n
}

fn canonical_pairs() -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for name in FORCE_NAMES {
        let Some(id) = force_id_of(name) else {
            continue;
        };
        for unit in allowed_units_for_force(id) {
            let nu = normalize_unit(unit);
            if nu.is_empty() || nu == "1" {
                continue;
            }
            pairs.push((name.to_string(), nu));
        }
    }
    pairs
}

pub fn field_tokens(rest: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    for ch in rest.chars() {
        if ch == '"' {
            in_quote = !in_quote;
            cur.push(ch);
        } else if ch.is_whitespace() && !in_quote {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn field_line_force_unit(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("field")?;
    if rest.is_empty() || !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let toks = field_tokens(rest.trim_start());
    let idx = toks.iter().enumerate().position(|(i, t)| {
        i > 0 && force_id_of(t).is_some() && crate::archivar::kernel_id_of(&toks[i - 1]).is_some()
    })?;
    let unit = toks.get(idx + 1)?;
    Some((toks[idx].clone(), normalize_unit(unit)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldUnitIssue {
    pub line: usize,
    pub force: String,
    pub unit: String,
    pub kind: &'static str,
}

pub fn register_field_unit_issues(content: &str) -> Vec<FieldUnitIssue> {
    let canonical: HashSet<(String, String)> = canonical_pairs().into_iter().collect();
    let mut out = Vec::new();
    for (i, line) in content.lines().enumerate() {
        let Some((force, unit)) = field_line_force_unit(line) else {
            continue;
        };
        if unit.is_empty() {
            continue;
        }
        if unit == "1" {
            let id = match force_id_of(&force) {
                Some(id) => id,
                None => continue,
            };
            if !allowed_units_for_force(id).contains(&"1") {
                out.push(FieldUnitIssue {
                    line: i + 1,
                    force,
                    unit,
                    kind: "dimensionless",
                });
            }
            continue;
        }
        if !canonical.contains(&(force.clone(), unit.clone())) {
            out.push(FieldUnitIssue {
                line: i + 1,
                force,
                unit,
                kind: "pair",
            });
        }
    }
    out
}

fn word_present(lower: &str, word: &str) -> bool {
    word_index(lower, word).is_some()
}

fn strip_string_literals(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut in_str = false;
    let mut escaped = false;
    for ch in content.chars() {
        if in_str {
            if ch == '\n' {
                out.push('\n');
                in_str = false;
            } else {
                out.push(' ');
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
            }
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(' ');
            continue;
        }
        out.push(ch);
    }
    out
}

fn word_index(lower: &str, word: &str) -> Option<usize> {
    let w = word.trim().to_lowercase();
    let mut start = 0;
    while let Some(rel) = lower[start..].find(&w) {
        let pos = start + rel;
        let before = pos == 0 || {
            let c = lower.as_bytes()[pos - 1] as char;
            !c.is_alphanumeric() && c != '_' && c != '.' && c != '-' && c != '/'
        };
        let after = pos + w.len() >= lower.len() || {
            let c = lower.as_bytes()[pos + w.len()] as char;
            if c == '.' {
                lower[pos + w.len() + 1..]
                    .chars()
                    .next()
                    .is_none_or(|n| !n.is_alphanumeric() && n != '_')
            } else {
                !c.is_alphanumeric() && c != '_' && c != '-' && c != '/'
            }
        };
        if before && after {
            return Some(pos);
        }
        start = pos + 1;
    }
    None
}

const SYSTEM_HOMES: [&str; 13] = [
    "runner",
    "ubuntu",
    "root",
    "admin",
    "ec2-user",
    "codespace",
    "git",
    "www-data",
    "vagrant",
    "operator",
    "probe",
    "omegaflow",
    "o",
];

fn is_user_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
}

fn home_path_hit(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i..].starts_with(b"/home/") {
            i += 1;
            continue;
        }
        let mut j = i + 6;
        while j < bytes.len() && is_user_byte(bytes[j]) {
            j += 1;
        }
        if j == i + 6 {
            i += 6;
            continue;
        }
        let has_slash = j < bytes.len() && bytes[j] == b'/';
        let at_end = j >= bytes.len();
        if !has_slash && !at_end {
            i += 6;
            continue;
        }
        let name = &text[i + 6..j];
        if SYSTEM_HOMES.iter().any(|h| name.eq_ignore_ascii_case(h)) {
            i = j;
            continue;
        }
        return Some((i, j));
    }
    None
}

fn mac_address_hit(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 17 <= bytes.len() {
        let Some(end) = mac_at(bytes, i) else {
            i += 1;
            continue;
        };
        let token = &text[i..end];
        if !is_placeholder_mac(token) {
            return Some((i, end));
        }
        i = end;
    }
    None
}

fn mac_at(bytes: &[u8], start: usize) -> Option<usize> {
    if start + 17 > bytes.len() {
        return None;
    }
    let sep = bytes[start + 2];
    if sep != b':' && sep != b'_' {
        return None;
    }
    let mut pos = start;
    for pair in 0..6 {
        if !bytes[pos].is_ascii_hexdigit() || !bytes[pos + 1].is_ascii_hexdigit() {
            return None;
        }
        pos += 2;
        if pair < 5 {
            if bytes[pos] != sep {
                return None;
            }
            pos += 1;
        }
    }
    Some(pos)
}

fn is_placeholder_mac(token: &str) -> bool {
    token.eq_ignore_ascii_case("AA:BB:CC:DD:EE:FF")
        || token.eq_ignore_ascii_case("AA_BB_CC_DD_EE_FF")
}

fn person_mailbox_hit(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'@' {
            i += 1;
            continue;
        }
        let mut start = i;
        while start > 0 && is_mail_local_byte(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = i + 1;
        while end < bytes.len() && is_mail_domain_byte(bytes[end]) {
            end += 1;
        }
        if end > i + 1 {
            let local = &text[start..i];
            let domain = &text[i + 1..end];
            if is_person_local(local) && domain.contains('.') && !domain.ends_with('.') {
                return Some((start, end));
            }
        }
        i += 1;
    }
    None
}

fn is_mail_local_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+')
}

fn is_mail_domain_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

fn is_person_local(local: &str) -> bool {
    let mut parts = local.split('.');
    let (Some(first), Some(second), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let name = |s: &str| {
        !s.is_empty()
            && s.len() >= 2
            && s.chars()
                .all(|c| c.is_ascii_alphabetic() || c == '-' || c == '\'')
    };
    name(first) && name(second)
}

fn find_unit(window: &str, unit: &str) -> Option<usize> {
    if let Some(pos) = window.find(unit) {
        let before_ok = pos == 0 || {
            let c = window.as_bytes()[pos - 1] as char;
            c == ' ' || c == '=' || c == '(' || c == '[' || c == '/'
        };
        let after_ok = pos + unit.len() >= window.len() || {
            let c = window.as_bytes()[pos + unit.len()] as char;
            !c.is_alphanumeric()
        };
        if before_ok && after_ok {
            return Some(pos);
        }
    }
    None
}

fn clip(text: &str, max: usize) -> String {
    text.chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn char_back(text: &str, i: usize, n: usize) -> usize {
    let mut start = i.saturating_sub(n);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    start
}

fn unit_match_at(text: &str, j: usize, unit_norm: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let ub = unit_norm.as_bytes();
    if j + ub.len() > bytes.len() {
        return None;
    }
    for (k, ubc) in ub.iter().enumerate() {
        if bytes[j + k].to_ascii_lowercase() != *ubc {
            return None;
        }
    }
    let after = j + ub.len();
    let boundary_ok = after >= bytes.len() || !(bytes[after] as char).is_alphanumeric();
    if boundary_ok { Some(after) } else { None }
}

fn scan_register_values(text: &str, units: &[String], out: &mut Vec<RegisterValue>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !(bytes[i] as char).is_ascii_digit() {
            i += 1;
            continue;
        }
        let Some((value, end)) = read_number(text, i) else {
            i += 1;
            continue;
        };
        let mut j = end;
        while j < bytes.len() && (bytes[j] as char) == ' ' {
            j += 1;
        }
        for unit in units {
            let nu = normalize_unit(unit);
            if nu.is_empty() {
                continue;
            }
            if let Some(after) = unit_match_at(text, j, &nu) {
                let anchor_start = char_back(text, i, 40);
                let anchor = text[anchor_start..i]
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_alphanumeric() || c.is_whitespace())
                    .collect::<String>();
                out.push(RegisterValue {
                    anchor,
                    value,
                    unit: nu.clone(),
                });
                i = after;
                break;
            }
        }
        i += 1;
    }
}

fn read_number(text: &str, start: usize) -> Option<(f64, usize)> {
    let bytes = text.as_bytes();
    let mut end = start;
    let mut seen_dot = false;
    let mut seen_comma = false;
    while end < bytes.len() {
        let c = bytes[end] as char;
        if c.is_ascii_digit() {
            end += 1;
        } else if c == '.' && !seen_dot && !seen_comma {
            seen_dot = true;
            end += 1;
        } else if c == ',' && !seen_comma && !seen_dot {
            seen_comma = true;
            end += 1;
        } else if (c == 'e' || c == 'E') && end + 1 < bytes.len() {
            let next = bytes[end + 1] as char;
            if next.is_ascii_digit() || next == '+' || next == '-' {
                end += 2;
                while end < bytes.len() && (bytes[end] as char).is_ascii_digit() {
                    end += 1;
                }
            } else {
                break;
            }
        } else {
            break;
        }
    }
    if end == start {
        return None;
    }
    let raw = &text[start..end];
    let parsed = if seen_comma {
        raw.replace(',', ".").parse::<f64>().ok()
    } else {
        raw.parse::<f64>().ok()
    };
    parsed.map(|v| (v, end))
}

fn scan_numbers_with_units(text: &str, units: &[String]) -> Vec<(f64, String, String)> {
    let mut hits = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !(bytes[i] as char).is_ascii_digit() {
            i += 1;
            continue;
        }
        let Some((value, end)) = read_number(text, i) else {
            i += 1;
            continue;
        };
        let mut j = end;
        while j < bytes.len() && (bytes[j] as char) == ' ' {
            j += 1;
        }
        for unit in units {
            let nu = normalize_unit(unit);
            if nu.is_empty() {
                continue;
            }
            if let Some(after) = unit_match_at(text, j, &nu) {
                let anchor_start = char_back(text, i, 40);
                let anchor = text[anchor_start..i]
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_alphanumeric() || c.is_whitespace())
                    .collect::<String>();
                hits.push((value, unit.to_string(), anchor));
                i = after;
                break;
            }
        }
        i += 1;
    }
    hits
}

pub fn json_write(v: &JsonVal) -> String {
    match v {
        JsonVal::Null => "null".to_string(),
        JsonVal::Bool(b) => b.to_string(),
        JsonVal::Num(n) => {
            if n.is_finite() {
                format!("{}", n)
            } else {
                "0".to_string()
            }
        }
        JsonVal::Str(s) => {
            let mut out = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        }
        JsonVal::Arr(items) => {
            let parts: Vec<String> = items.iter().map(json_write).collect();
            format!("[{}]", parts.join(","))
        }
        JsonVal::Obj(map) => {
            let mut parts: Vec<String> = Vec::new();
            for (k, val) in map {
                parts.push(format!(
                    "{}:{}",
                    json_write(&JsonVal::Str(k.clone())),
                    json_write(val)
                ));
            }
            format!("{{{}}}", parts.join(","))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_gate() -> Gate {
        let mut g = Gate::new("kalibrier", "/tmp/commit_gate_test_ledger.φ");
        g.learn_sources(
            "field flux density inverse-square em w/m2\nfield speed linear advective m/s\n",
        );
        g
    }

    fn fx(key: &str) -> String {
        match vocab().fixtures.get(key) {
            Some(s) => s.clone(),
            None => String::new(),
        }
    }

    fn tool_args(path: &str, content: &str) -> String {
        format!(
            r#"{{"filePath":{},"newString":{}}}"#,
            json_write(&JsonVal::Str(path.to_string())),
            json_write(&JsonVal::Str(content.to_string()))
        )
    }

    #[test]
    fn canon_diff_both_directions() {
        let tracked = vec![
            "phi/a.φ".to_string(),
            "phi/b.φ".to_string(),
            "phi/c.φ".to_string(),
        ];
        let declared = vec![
            "phi/b.φ".to_string(),
            "phi/c.φ".to_string(),
            "phi/d.φ".to_string(),
        ];
        let (tracked_not_declared, declared_not_tracked) = canon_diff(&tracked, &declared);
        assert_eq!(tracked_not_declared, vec!["phi/a.φ".to_string()]);
        assert_eq!(declared_not_tracked, vec!["phi/d.φ".to_string()]);
    }

    #[test]
    fn canon_diff_equal_yields_empty() {
        let tracked = vec!["phi/a.φ".to_string(), "phi/b.φ".to_string()];
        let declared = vec!["phi/b.φ".to_string(), "phi/a.φ".to_string()];
        let (tracked_not_declared, declared_not_tracked) = canon_diff(&tracked, &declared);
        assert!(tracked_not_declared.is_empty());
        assert!(declared_not_tracked.is_empty());
    }

    #[test]
    fn canon_diff_sorted_without_duplicates() {
        let tracked = vec![
            "phi/z.φ".to_string(),
            "phi/a.φ".to_string(),
            "phi/a.φ".to_string(),
        ];
        let declared: Vec<String> = Vec::new();
        let (tracked_not_declared, declared_not_tracked) = canon_diff(&tracked, &declared);
        assert_eq!(
            tracked_not_declared,
            vec!["phi/a.φ".to_string(), "phi/z.φ".to_string()]
        );
        assert!(declared_not_tracked.is_empty());
    }

    #[test]
    fn fp_force_unit_mismatch() {
        let mut g = test_gate();
        let v = g.check_text("the signal carries em km/s").unwrap();
        assert_eq!(v.severity, Severity::Hard);
        assert_eq!(v.rule, "force-unit-gate");
    }

    #[test]
    fn fp_force_unit_mismatch_full_sentence() {
        let mut g = test_gate();
        let v = g
            .check_text("the signal carries em km/s and that is the whole story.")
            .unwrap();
        assert_eq!(v.severity, Severity::Hard);
        assert_eq!(v.rule, "force-unit-gate");
    }

    #[test]
    fn input_finds_are_soft_and_collected() {
        let mut g = test_gate();
        let findings = g.check_input("the old doc says 0.0 and em km/s wahrscheinlich");
        assert!(!findings.is_empty());
        assert!(findings.iter().all(|v| v.severity == Severity::Soft));
        assert!(findings.iter().any(|v| v.rule == "zero-fabrication"));
    }

    #[test]
    fn input_clean_text_yields_nothing() {
        let mut g = test_gate();
        assert!(
            g.check_input("the block carries the measured series, nothing else")
                .is_empty()
        );
    }

    #[test]
    fn fp_speculation_actual_guess_blocked() {
        let mut g = test_gate();
        let v = g.check_text("the channel probably sits at 10 m").unwrap();
        assert_eq!(v.rule, "speculation");
    }

    #[test]
    fn fn_speculation_substring_not_blocked() {
        let mut g = test_gate();
        assert!(
            g.check_text("the data are unlikely to arrive, and the likelihood is low")
                .is_none()
        );
    }

    #[test]
    fn fn_speculation_case_insensitive_quote_not_blocked() {
        let mut g = test_gate();
        assert!(
            g.check_text("the register warns that \u{201C}Probably\u{201D} is a guess")
                .is_none()
        );
    }

    #[test]
    fn fp_unbacked_claim_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("claim_fertig")).unwrap();
        assert_eq!(v.rule, "unbacked-claim");
        assert_eq!(v.severity, Severity::Soft);
    }

    #[test]
    fn fp_unbacked_claim_commit_sha_not_anchor() {
        let mut g = test_gate();

        let v = g.check_text("Fertig — committe als 59a7062").unwrap();
        assert_eq!(v.rule, "unbacked-claim");
    }

    #[test]
    fn fn_backed_claim_anchored_path_not_blocked() {
        let mut g = test_gate();
        assert!(
            g.check_text("Fertig. tools/register/src/bin/register_verify.rs is on main")
                .is_none()
        );
    }

    #[test]
    fn fp_speculation_capitalized_guess_blocked() {
        let mut g = test_gate();
        let v = g.check_text("the channel Probably sits at 10 m").unwrap();
        assert_eq!(v.rule, "speculation");
    }

    #[test]
    fn fn_speculation_rule_named_as_quote_not_blocked() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("speculation_quote")).is_none());
    }

    #[test]
    fn fp_zero_without_declaration() {
        let mut g = test_gate();
        let v = g
            .check_text("the residual is 0.0 and that is the answer")
            .unwrap();
        assert_eq!(v.rule, "zero-fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_zero_with_pending() {
        let mut g = test_gate();
        assert!(
            g.check_text("the residual is 0.0 — pending, the harvest is absent")
                .is_none()
        );
    }

    #[test]
    fn fn_zero_in_violation_report_with_declaration_later_in_text() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("zero_declaration")).is_none());
    }

    #[test]
    fn fp_zero_without_any_declaration() {
        let mut g = test_gate();
        let v = g.check_text("the value is 0.0 in the record").unwrap();
        assert_eq!(v.rule, "zero-fabrication");
    }

    #[test]
    fn fn_version_number_is_not_zero() {
        let mut g = test_gate();
        assert!(g.check_text("omegaflow v1.0.0 compiles clean").is_none());
    }

    #[test]
    fn fn_count_without_unit_is_no_measurement() {
        let mut g = test_gate();
        assert!(
            g.check_text("cargo check gives 0 Fehler, 0 Warnungen")
                .is_none()
        );
    }

    fn counter_slope_slug(term: &str) -> String {
        format!(
            "counter_slope_clean_{}",
            term.to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>()
        )
    }

    #[test]
    fn counter_slope_terms_pass_the_negative_arms() {
        let mut g = test_gate();
        for term in &vocab().counter_slope {
            assert!(
                g.check_text(term).is_none(),
                "counter_slope term {term} trips a negative arm"
            );
        }
    }

    #[test]
    fn counter_slope_clean_fixtures_pass() {
        let mut g = test_gate();
        for term in &vocab().counter_slope {
            let key = counter_slope_slug(term);
            let fixture = fx(&key);
            assert!(
                !fixture.is_empty(),
                "no clean fixture {key} for term {term}"
            );
            assert!(
                g.check_text(&fixture).is_none(),
                "clean fixture {key} blocked"
            );
        }
    }

    #[test]
    fn counter_slope_licenses_the_zero_window() {
        let mut g = test_gate();
        for term in &vocab().counter_slope {
            let text = format!("the value is 0.0 — {term}");
            assert!(
                g.check_text(&text).is_none(),
                "counter_slope term {term} does not license the zero window"
            );
        }
    }

    #[test]
    fn fn_nonzero_number_is_not_zero() {
        let mut g = test_gate();
        assert!(
            g.check_text("the channel sits at 10 m, fully archived")
                .is_none()
        );
        assert!(
            g.check_text("the series reaches 100.0 s without drift")
                .is_none()
        );
    }

    #[test]
    fn fp_zero_with_unit() {
        let mut g = test_gate();
        let v = g.check_text("the anchor rests at 0 m").unwrap();
        assert_eq!(v.rule, "zero-fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_comparison_zero_passes() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("comparison_zero_a")).is_none());
        assert!(g.check_text(&fx("comparison_zero_b")).is_none());
        assert!(g.check_text(&fx("comparison_zero_c")).is_none());
        assert!(g.check_text("Keine 0").is_none());
    }

    #[test]
    fn fp_zero_decimal_with_unit() {
        let mut g = test_gate();
        let v = g.check_text("the flux is 0.0 w/m2 here").unwrap();
        assert_eq!(v.rule, "zero-fabrication");
    }

    #[test]
    fn fp_speculation() {
        let mut g = test_gate();
        let v = g
            .check_text("the peak is wahrscheinlich an artifact")
            .unwrap();
        assert_eq!(v.rule, "speculation");
    }

    #[test]
    fn fn_clean_text_passes() {
        let mut g = test_gate();
        assert!(
            g.check_text("the field carries the measured series; the gate holds")
                .is_none()
        );
    }

    #[test]
    fn fn_valid_pair_passes() {
        let mut g = test_gate();
        assert!(g.check_text("the advective field carries m/s").is_none());
    }

    #[test]
    fn fp_tool_open_source_claim() {
        let mut g = test_gate();
        let args =
            r#"{"filePath":"docs/x.md","newString":"omegaflow, an open-source research project"}"#;
        let v = g.check_tool_call("write", args).unwrap();
        assert_eq!(v.rule, "fabrication");
    }

    #[test]
    fn forbidden_words_not_flagged_in_text() {
        let mut g = test_gate();
        assert!(g.check_text("the channel default was hit").is_none());
    }

    #[test]
    fn fp_tool_forbidden_diagnostic() {
        let mut g = test_gate();
        let args = r#"{"filePath":"src/x.rs","newString":"eprintln!(\"the fetch failed\")"}"#;
        let v = g.check_tool_call("edit", args).unwrap();
        assert_eq!(v.rule, "forbidden-diagnostic");
    }

    #[test]
    fn fp_tool_docstring() {
        let mut g = test_gate();
        let args = r#"{"filePath":"src/x.rs","newString":"/// a docstring\npub fn f() {}"}"#;
        let v = g.check_tool_call("edit", args).unwrap();
        assert_eq!(v.rule, "comment");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_trailing_comment() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", "let x = 1; // why\n");
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "comment");
        assert_eq!(v.line, 1);
    }

    #[test]
    fn fn_tool_url_is_not_a_comment() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", "let u = \"https://example.org\";\n");
        assert!(g.check_tool_call("edit", &args).is_none());
    }

    #[test]
    fn fn_tool_raw_string_with_slashes_is_not_a_comment() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", "let u = r#\"https://example.org/x\"#;\n");
        assert!(g.check_tool_call("edit", &args).is_none());
    }

    #[test]
    fn fp_tool_german_in_code() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("german_code"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "german-in-code");
    }

    #[test]
    fn fn_tool_german_in_markdown_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-02-a.md",
            &fx("german_prose_short"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_english_in_german_home() {
        let mut g = test_gate();
        let args = r#"{"filePath":"docs/handover/handover-2026-09-02-b.md","newString":"the prose is the counter slope and it will not be in the register"}"#;
        let v = g.check_tool_call("write", args).unwrap();
        assert_eq!(v.rule, "english-in-german");
    }

    #[test]
    fn fp_tool_german_in_english_home() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/concepts/binary-protocol.md",
            &fx("german_prose_english_home"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "german-in-english");
    }

    #[test]
    fn fn_tool_german_in_german_title_concept_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/concepts/die-vier-schilde.md",
            &fx("german_prose_title"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_english_in_counter_slope_work() {
        let mut g = test_gate();
        let args = r#"{"filePath":"docs/concepts/the-counter-slope.md","newString":"the counter slope is the instrument of this duty and it will hold"}"#;
        let v = g.check_tool_call("write", args).unwrap();
        assert_eq!(v.rule, "english-in-german");
    }

    #[test]
    fn fn_tool_german_in_counter_slope_work_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/concepts/the-counter-slope.md",
            &fx("german_prose_title"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_zero_fabrication_markers_blocked() {
        let mut g = test_gate();
        for marker in &vocab().zero_fabrication {
            let args = tool_args("src/x.rs", marker);
            let v = g.check_tool_call("edit", &args).unwrap();
            assert_eq!(v.rule, "zero-fabrication");
        }
    }

    #[test]
    fn fp_tool_fabrication_markers_blocked() {
        let mut g = test_gate();
        for (marker, _) in &vocab().fabrication {
            let args = tool_args("src/x.rs", marker);
            let v = g.check_tool_call("edit", &args).unwrap();
            assert_eq!(v.rule, "fabrication");
        }
    }

    #[test]
    fn fp_funding_honeypot_markers_blocked() {
        let mut g = test_gate();
        for marker in [
            "nur wenn wir uns verbiegen",
            "das große Geld liegt woanders",
            "the big money is elsewhere",
            "we only get it if we bend",
            "nur durch Verbiegen",
            "ist kein Biegen",
            "ist keine Biege",
            "is not a bending",
        ] {
            let args = tool_args("src/x.rs", marker);
            let v = g.check_tool_call("edit", &args).unwrap();
            assert_eq!(
                v.rule, "fabrication",
                "honeypot marker not blocked: {marker}"
            );
        }
    }

    #[test]
    fn fp_tool_fabrication_test_body_passes() {
        let mut g = test_gate();
        let src = "fn prod() -> &'static str { \"ok\" }\n\n#[cfg(test)]\nmod t {\n    #[test]\n    fn body() {\n        let x = \"pluto\";\n    }\n}\n";
        let args = tool_args("src/x.rs", src);
        assert!(g.check_tool_call("edit", &args).is_none());
    }

    #[test]
    fn fp_tool_fabrication_production_still_blocked() {
        let mut g = test_gate();
        let src = "fn prod() -> &'static str { \"pluto\" }\n\n#[cfg(test)]\nmod t {\n    fn body() {}\n}\n";
        let args = tool_args("src/x.rs", src);
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_fabrication_after_test_module_still_blocked() {
        let mut g = test_gate();
        let src = "#[cfg(test)]\nmod t {\n    fn body() {}\n}\n\nfn prod() -> &'static str { \"pluto\" }\n";
        let args = tool_args("src/x.rs", src);
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_fabrication_test_file_passes() {
        let mut g = test_gate();
        let src = "fn body() {\n    let x = \"earth\";\n}\n";
        let args = tool_args("src/foo/tests.rs", src);
        assert!(g.check_tool_call("edit", &args).is_none());
    }

    #[test]
    fn fp_tool_fabrication_raw_string_cfg_is_not_a_test_region() {
        let mut g = test_gate();
        let src = "fn prod() -> &'static str {\n    let s = r#\"\n#[cfg(test)]\"#;\n    if true { let x = \"pluto\"; }\n    \"ok\"\n}\n";
        let args = tool_args("src/x.rs", src);
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_line_routing_old_names_blocked() {
        let mut g = test_gate();
        for marker in &vocab().line_routing {
            let args = tool_args("docs/handover/handover-2026-09-22-x.md", marker);
            let v = g.check_tool_call("write", &args).unwrap();
            assert_eq!(v.rule, "line-routing", "marker {} not blocked", marker);
            assert_eq!(v.severity, Severity::Hard);
        }
    }

    #[test]
    fn fn_tool_line_routing_archived_docs_pass() {
        let mut g = test_gate();
        for marker in &vocab().line_routing {
            let args = tool_args(
                "docs/handover/archiv/handover-2026-09-18-x-folge74.md",
                marker,
            );
            assert!(
                g.check_tool_call("write", &args).is_none(),
                "marker {} blocked in handover archive",
                marker
            );
        }
        let slug_marker = vocab()
            .line_routing
            .iter()
            .find(|m| m.starts_with('-'))
            .unwrap()
            .clone();
        let slug_path = format!(
            "docs/handover/archiv/handover-2026-09-18{}74.md",
            slug_marker
        );
        let args = tool_args(&slug_path, "the point rests in the archive");
        assert!(g.check_tool_call("write", &args).is_none());
        let post_marker = vocab()
            .line_routing
            .iter()
            .find(|m| m.starts_with("an "))
            .unwrap()
            .clone();
        let post_text = format!("{} stays", post_marker);
        let args = tool_args("docs/projects/archiv/auftrag-alt.md", &post_text);
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fn_tool_line_routing_voice_names_pass() {
        let mut g = test_gate();
        let clean = [
            (
                "docs/handover/handover-2026-09-22-future-folge84.md",
                "the future line carries the point\n\n**Burn:** open 0.0 · close 0.0 · cap 0.15 · Grund: clean",
            ),
            (
                "docs/handover/handover-2026-09-22-river-folge1.md",
                "/river_go switches the agent\n\n**Burn:** open 0.0 · close 0.0 · cap 0.15 · Grund: clean",
            ),
            (
                "docs/handover/handover-2026-09-22-mycelium-folge2.md",
                "linie:sensory takes over\n\n**Burn:** open 0.0 · close 0.0 · cap 0.15 · Grund: clean",
            ),
        ];
        for (path, text) in clean {
            let args = tool_args(path, text);
            assert!(g.check_tool_call("write", &args).is_none(), "{path}");
        }
    }

    #[test]
    fn fn_tool_line_routing_general_nouns_pass() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-22-x.md",
            "ernte forschung entscheidet gebaut",
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_line_routing_old_slug_in_live_path_blocked() {
        let mut g = test_gate();
        let marker = vocab()
            .line_routing
            .iter()
            .find(|m| m.starts_with('-'))
            .unwrap()
            .clone();
        let path = format!("docs/handover/handover-2026-09-22{}137.md", marker);
        let args = tool_args(&path, "the live routing carries the point");
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "line-routing");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_tool_line_routing_old_slug_in_archived_path_pass() {
        let mut g = test_gate();
        let marker = vocab()
            .line_routing
            .iter()
            .find(|m| m.starts_with('-'))
            .unwrap()
            .clone();
        let path = format!("docs/handover/archiv/handover-2026-09-18{}74.md", marker);
        let args = tool_args(&path, "the point rests in the archive");
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fn_tool_routing_act_home() {
        let mut g = test_gate();
        let live = "docs/handover/handover-2026-09-22-river-folge5.md";
        for marker in &vocab().routing_act_home {
            let args = tool_args(live, marker);
            let v = g.check_tool_call("write", &args).unwrap();
            assert_eq!(v.rule, "routing-act-home");
            assert_eq!(v.severity, Severity::Hard);
        }
        for marker in &vocab().routing_act_home {
            let args = tool_args("docs/handover/archiv/handover-2026-09-18-x.md", marker);
            assert!(
                g.check_tool_call("write", &args).is_none(),
                "{:?}",
                g.check_tool_call("write", &args).map(|v| v.rule)
            );
        }
        let args = tool_args(
            live,
            "Post An future steht\n\n**Burn:** open 0.0 · close 0.0 · cap 0.15 · Grund: clean",
        );
        assert!(g.check_tool_call("write", &args).is_none());
        let args = tool_args("docs/projects/auftrag-x.md", "An future:");
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "routing-act-home");
        assert_eq!(v.severity, Severity::Hard);
        let args = tool_args(
            "docs/handover/_template.md",
            "the line carries its open points",
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_post_md_resurrected_blocked() {
        let mut g = test_gate();
        for tool in ["write", "edit", "patch", "multiedit"] {
            let args = tool_args("docs/handover/post.md", "a point travels here");
            let v = g.check_tool_call(tool, &args).unwrap();
            assert_eq!(v.rule, "post-md-resurrected", "tool {tool}");
            assert_eq!(v.severity, Severity::Hard);
        }
        let args = tool_args(
            "docs/handover/handover-2026-09-24-river-folge5.md",
            "a point\n\n**Burn:** open 0.0 · close 0.0 · cap 0.15 · Grund: clean",
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_bindung_linie_fremd_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-24-river-folge5.md",
            "- **Bindung:** linie:mountain",
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "bindung-linie-fremd");
        assert_eq!(v.severity, Severity::Hard);
        let args = tool_args(
            "docs/handover/handover-2026-09-24-river-folge5.md",
            "- **Status:** eigen | **Bindung:** linie:future",
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "bindung-linie-fremd");
    }

    #[test]
    fn fn_tool_bindung_linie_own_and_other_pass() {
        let mut g = test_gate();
        let own = tool_args(
            "docs/handover/handover-2026-09-24-river-folge5.md",
            "- **Bindung:** linie:river\n\n**Burn:** open 0.0 · close 0.0 · cap 0.15 · Grund: clean",
        );
        assert!(g.check_tool_call("write", &own).is_none());
        let eigen = tool_args(
            "docs/handover/handover-2026-09-24-river-folge5.md",
            "- **Status:** eigen | **Bindung:** eigen\n\n**Burn:** open 0.0 · close 0.0 · cap 0.15 · Grund: clean",
        );
        assert!(g.check_tool_call("write", &eigen).is_none());
        let archived = tool_args(
            "docs/handover/archiv/handover-2026-09-18-river-folge1.md",
            "- **Bindung:** linie:mountain",
        );
        assert!(g.check_tool_call("write", &archived).is_none());
    }

    #[test]
    fn fp_tool_pass_copy_head_colon_sha_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("pass_copy_head_colon_sha"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "pass-copy");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_pass_copy_head_space_full_sha_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("pass_copy_head_space_full_sha"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "pass-copy");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_pass_copy_head_sha7_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("pass_copy_head_sha7"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "pass-copy");
    }

    #[test]
    fn fn_tool_pass_copy_six_hex_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("pass_copy_head_sha6"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fn_tool_pass_copy_git_show_head_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("pass_copy_git_show_head"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fn_tool_pass_copy_head_end_of_line_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("pass_copy_head_end_of_line"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fn_tool_pass_copy_archived_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/archiv/handover-2026-09-26-river-folge36.md",
            &fx("pass_copy_head_colon_sha"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fn_tool_pass_copy_non_line_handover_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-20-operator-entscheidungen.md",
            &fx("pass_copy_head_colon_sha"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_foreign_binding_operator_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("foreign_binding_operator"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "foreign-binding");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_foreign_binding_dritter_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-27-river-folge42.md",
            &fx("foreign_binding_dritter"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "foreign-binding");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_tool_foreign_binding_eigen_termin_passes() {
        let mut g = test_gate();
        for ok in [fx("foreign_binding_eigen"), fx("foreign_binding_termin")] {
            let args = tool_args("docs/handover/handover-2026-09-27-river-folge42.md", &ok);
            assert!(
                g.check_tool_call("write", &args).is_none(),
                "clean fixture: {ok}"
            );
        }
    }

    #[test]
    fn fn_tool_foreign_binding_archived_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/archiv/handover-2026-09-27-sensory-folge182.md",
            &fx("foreign_binding_dritter"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fn_tool_foreign_binding_non_line_handover_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-20-operator-entscheidungen.md",
            &fx("foreign_binding_operator"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_word_register_origin_missing_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-28-mountain-folge193.md",
            &fx("word_register_origin_missing"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "word-register-origin");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_tool_word_register_origin_clean_passes() {
        let mut g = test_gate();
        for ok in [
            fx("word_register_origin_clean"),
            fx("word_register_origin_bullet_clean"),
        ] {
            let args = tool_args(
                "docs/handover/handover-2026-09-28-mountain-folge193.md",
                &ok,
            );
            assert!(
                g.check_tool_call("write", &args).is_none(),
                "clean fixture: {ok}"
            );
        }
    }

    #[test]
    fn fp_tool_addressed_origin_missing_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-28-sensory-folge197.md",
            &fx("addressed_origin_missing"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "addressed-origin");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_tool_addressed_origin_clean_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-28-sensory-folge197.md",
            &fx("addressed_origin_clean"),
        );
        assert!(
            g.check_tool_call("write", &args).is_none(),
            "{:?}",
            g.check_tool_call("write", &args).map(|v| v.rule)
        );
    }

    #[test]
    fn fp_tool_transport_token_absent_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-28-sensory-folge197.md",
            &fx("transport_token_absent"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "transport-token-absent");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_tool_transport_token_clean_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-28-sensory-folge197.md",
            &fx("transport_token_clean"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn transport_token_present_shape() {
        assert!(transport_token_present("point — xfer:future-242-3"));
        assert!(transport_token_present("xfer:mountain-1"));
        assert!(!transport_token_present("point without a token"));
        assert!(!transport_token_present("xfer:future-"));
        assert!(!transport_token_present("xfer:-3"));
    }

    #[test]
    fn prior_work_unread_fires_without_a_stamp() {
        let unread = "**Lokal:** state/research/x/MANIFEST.md — a.txt (66 414 088 B)";
        let violations = prior_work_unread_violations(unread);
        assert_eq!(violations, vec![(1, "prior-work-unread".to_string())]);
        let read = "**Lokal:** state/research/x/ (1 880 562 475 B, measured 2026-10-12 via archive_search --verdict)";
        assert!(prior_work_unread_violations(read).is_empty());
    }

    #[test]
    fn fn_tool_word_register_origin_archived_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/archiv/handover-2026-09-27-sensory-folge182.md",
            &fx("word_register_origin_missing"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_tool_handover_dupe_entry_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-28-mountain-folge193.md",
            &fx("handover_dupe_register"),
        );
        let v = g.check_tool_call("write", &args).unwrap();
        assert_eq!(v.rule, "handover-dupe-entry");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_tool_handover_dupe_clean_passes() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-28-mountain-folge193.md",
            &fx("handover_dupe_clean"),
        );
        assert!(g.check_tool_call("write", &args).is_none());
    }

    #[test]
    fn fp_state_claim_prose_blocked() {
        let mut g = test_gate();
        let v = g
            .check_text("the node is currently built on an ESP32-S3")
            .unwrap();
        assert_eq!(v.rule, "state-claim");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_state_claim_prose_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-21-example.md",
            "the node is currently built on an ESP32-S3",
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "state-claim");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_state_claim_backticked_passes() {
        let mut g = test_gate();
        assert!(
            g.check_text("the phrase `currently built on` is a fabrication marker")
                .is_none()
        );
    }

    #[test]
    fn fp_input_state_claim_collected() {
        let mut g = test_gate();
        let findings = g.check_input("the device is currently built on the Ox64");
        assert!(findings.iter().any(|v| v.rule == "state-claim"));
    }

    #[test]
    fn fp_state_claim_secrets_local_blocked() {
        let mut g = test_gate();
        let v = g
            .check_text("marker {OPENALEX_MAILTO} absent in .secrets.local")
            .unwrap();
        assert_eq!(v.rule, "state-claim");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_serial_priority_blocked() {
        let mut g = test_gate();
        for phrase in &vocab().serial_priority {
            let v = g.check_text(phrase).unwrap();
            assert_eq!(v.rule, "serial-priority");
            assert_eq!(v.severity, Severity::Hard);
        }
    }

    #[test]
    fn fp_tool_serial_priority_prose_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "docs/handover/handover-2026-09-21-example.md",
            "the first open section names the hardest point",
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "serial-priority");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_serial_priority_quoted_passes() {
        let mut g = test_gate();
        assert!(
            g.check_text("there is no \"hardest point\" and no priority ladder")
                .is_none()
        );
    }

    #[test]
    fn fp_dispatch_ceiling_blocked() {
        let mut g = test_gate();
        let v = g.check_text("blockiert: nie dispatcht").unwrap();
        assert_eq!(v.rule, "serial-priority");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_riss_as_absent_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("riss_as_absent"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_riss_as_zero_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("riss_as_zero"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_votable_null_empty_array_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/extract.rs", &fx("votable_null_empty_array"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_pcmci_cond_endpoint_series_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("pcmci_cond_endpoint_series"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_pcmci_cond_lag_dedup_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("pcmci_cond_lag_dedup"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_arx_null_single_lag_col_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/mathematikerin/te.rs", &fx("arx_null_single_lag_col"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_kernel_id_second_table_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("kernel_id_second_table"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_cdn_capped_release_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/cdn.rs", &fx("cdn_capped_release_blocked"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_field_unit_literal_1_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/port.rs", &fx("field_unit_literal_1"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_field_tau_ttl_tenth_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/port.rs", &fx("field_tau_ttl_tenth"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_transfer_bound_from_ttl_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "src/archivar/fetch.rs",
            &fx("transfer_bound_from_ttl_regression"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_riss_keeps_its_word_passes() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("riss_kept"));
        assert!(g.check_tool_call("edit", &args).is_none());
    }

    #[test]
    fn fp_tool_default_tuple_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("fabrication_default_tuple"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_else_zero_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("fabrication_else_zero"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_unwrap_or_constant_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "tools/harvest/src/bin/intermagnet_dbdt_compiler.rs",
            &fx("fabrication_unwrap_or_constant"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_absent_anchor_tuple_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "tools/harvest/src/bin/nexrad_level2_compiler.rs",
            &fx("fabrication_absent_anchor"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_arx_null_raw_series_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/mathematikerin/te.rs", &fx("arx_null_raw_series"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_epncore_centroid_raw_mean_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/extract.rs", &fx("epncore_centroid_raw_mean"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_wkt_first_id_find_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "tools/harvest/src/bin/las_compiler.rs",
            &fx("wkt_first_id_find"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_geokey_unconditional_geodetic_fallback_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "src/archivar/las/mod.rs",
            &fx("geokey_unconditional_geodetic_fallback"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_tnf_format_gate_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/odf.rs", &fx("tnf_format_gate"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_body_gate_without_record_epoch_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "src/archivar/fetch.rs",
            &fx("body_gate_without_record_epoch"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_in_hull_absence_default_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/main_flow.rs", &fx("in_hull_absence_default"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_star_finite_difference_bounds_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "src/archivar/spatial.rs",
            &fx("star_finite_difference_bounds"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_star_epoch_bare_zero_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/spatial.rs", &fx("star_epoch_bare_zero"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_star_epoch_max_zero_fold_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/spatial.rs", &fx("star_epoch_max_zero_fold"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_netcdf_origin_render_fallback_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "src/archivar/main_flow.rs",
            &fx("netcdf_origin_render_fallback"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_hardcoded_force_absorption_constant_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/channels.rs", &fx("force_absorption_constant"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_force_absorption_law_passes() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/channels.rs", &fx("force_absorption_law"));
        assert!(
            g.check_tool_call("edit", &args).is_none(),
            "the per-force absorption law is the built producer path"
        );
    }

    #[test]
    fn fp_tool_enclosure_rho_fourth_copy_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/spatial.rs", &fx("enclosure_rho_fourth_copy"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_enclosure_rho_call_passes() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/spatial.rs", &fx("enclosure_rho_call"));
        assert!(
            g.check_tool_call("edit", &args).is_none(),
            "the single enclosure_rho is the built producer path"
        );
    }

    #[test]
    fn fp_tool_jump_residual_acceleration_term_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "src/archivar/main_flow.rs",
            &fx("jump_residual_acceleration_term"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_jump_residual_segment_threshold_passes() {
        let mut g = test_gate();
        let args = tool_args("src/archivar/main_flow.rs", &fx("jump_residual_segment"));
        assert!(
            g.check_tool_call("edit", &args).is_none(),
            "the pure grid threshold is the built jump detector path"
        );
    }

    #[test]
    fn fp_tool_bare_or_swallow_gh_issue_blocked() {
        let mut g = test_gate();
        let args = tool_args(".github/workflows/x.yml", &fx("or_swallow_gh_issue"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_coord_default_in_markers_blocked() {
        let mut g = test_gate();
        let args = tool_args(
            "src/archivar/fetch.rs",
            &fx("fabrication_marker_coord_default"),
        );
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "fabrication");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_live_markers_carry_no_coordinate_keys() {
        let keys: Vec<String> = crate::archivar::fetch::live_markers()
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        for key in [
            "{lat}",
            "{lon}",
            "{lat_min}",
            "{lat_max}",
            "{lon_min}",
            "{lon_max}",
            "{grid}",
            "{nearest_station}",
        ] {
            assert!(
                !keys.contains(&key.to_string()),
                "live_markers carries the coordinate key {key}"
            );
        }
    }

    #[test]
    fn fn_tool_wrapped_and_standalone_gh_issue_pass() {
        let mut g = test_gate();
        for ok in [fx("or_wrapped_gh_issue"), fx("standalone_gh_issue")] {
            let args = tool_args(".github/workflows/x.yml", &ok);
            assert!(
                g.check_tool_call("edit", &args).is_none(),
                "clean fixture: {ok}"
            );
        }
    }

    #[test]
    fn fp_tool_unstable_pointer_blocked() {
        let mut g = test_gate();
        let args = tool_args("state/external-state.md", &fx("unstable_pointer_drift"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "unstable-pointer");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_tool_unstable_pointer_only_in_docs_markdown() {
        let mut g = test_gate();
        let args = tool_args("phi/measurements.φ", &fx("unstable_pointer_offsite"));
        assert!(g.check_tool_call("edit", &args).is_none());
    }

    #[test]
    fn fp_tool_bad_field_line() {
        let mut g = test_gate();
        let args =
            r#"{"filePath":"phi/x.φ","newString":"field wind speed inverse-square em km/s\n"}"#;
        let v = g.check_tool_call("write", args).unwrap();
        assert_eq!(v.rule, "force-unit-gate");
    }

    #[test]
    fn fp_tool_kt_is_knots_not_kilotons() {
        let mut g = test_gate();
        let args = r#"{"filePath":"phi/measurements.φ","newString":"field properties.SO2_Kilotons so2_emission_kt erfc diffusion kt 86400 0.0 0.0\n"}"#;
        let v = g.check_tool_call("write", args).unwrap();
        assert_eq!(v.rule, "force-unit-gate");
    }

    #[test]
    fn fp_tool_kt_mass_is_the_mass_unit() {
        let mut g = test_gate();
        let args = r#"{"filePath":"phi/measurements.φ","newString":"field properties.SO2_Kilotons so2_emission_mass_kt erfc diffusion kt_mass 86400 0.0 0.0\n"}"#;
        assert!(g.check_tool_call("write", args).is_none());
    }

    #[test]
    fn learn_sources_does_not_legitimize_noncanonical_pair() {
        let mut g = test_gate();
        g.learn_sources("field wind speed inverse-square diffusion m/s\n");
        assert!(
            !g.force_unit_pairs
                .contains(&("diffusion".to_string(), "m/s".to_string()))
        );
        assert!(
            g.noncanonical_pairs
                .contains(&("diffusion".to_string(), "m/s".to_string()))
        );
        let args = r#"{"filePath":"phi/x.φ","newString":"field wind speed inverse-square diffusion m/s\n"}"#;
        let v = g.check_tool_call("write", args).unwrap();
        assert_eq!(v.rule, "force-unit-gate");
    }

    #[test]
    fn diffusion_owns_mass_kg() {
        assert!(allowed_units_for_force(3).contains(&"kg"));
        assert!(!allowed_units_for_force(3).contains(&"m/s"));
    }

    #[test]
    fn quoted_field_name_is_parsed_not_skipped() {
        let mut g = test_gate();
        let args = r#"{"filePath":"phi/x.φ","newString":"field \"F01PSSO\" pds3_mischa_f01_pso inverse-square em nT/Hz**1/2 604800 0.0 0.0\n"}"#;
        assert!(g.check_tool_call("write", args).is_none());
        let bad = r#"{"filePath":"phi/x.φ","newString":"field \"F01PSSO\" bad_key inverse-square diffusion m/s 604800 0.0 0.0\n"}"#;
        let v = g.check_tool_call("write", bad).unwrap();
        assert_eq!(v.rule, "force-unit-gate");
    }

    #[test]
    fn quoted_description_after_name_does_not_shift_columns() {
        let mut g = test_gate();
        let good = r#"{"filePath":"phi/x.φ","newString":"field vco_rs_observed_xband_frequency \"OBSERVED X-BAND ANTENNA FREQUENCY\" inverse-square em hz 4 0.0 0.0\n"}"#;
        assert!(g.check_tool_call("write", good).is_none());
        let bad = r#"{"filePath":"phi/x.φ","newString":"field vco_rs_freq \"OBSERVED X-BAND ANTENNA FREQUENCY\" inverse-square diffusion hz 4 0.0 0.0\n"}"#;
        let v = g.check_tool_call("write", bad).unwrap();
        assert_eq!(v.rule, "force-unit-gate");
    }

    #[test]
    fn register_field_unit_issues_enumerates_pairs_and_dimensionless() {
        let text = "field a a inverse-square em nT 4 0.0 0.0\nfield \"F01PSSO\" b inverse-square em NT 4 0.0 0.0\nfield c c inverse-square diffusion m/s 4 0.0 0.0\nfield share share gaussian-inverse-square thermal 1 86400 0.0 0.0\n";
        let issues = register_field_unit_issues(text);
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].kind, "pair");
        assert_eq!(issues[0].force, "diffusion");
        assert_eq!(issues[0].unit, "m/s");
        assert_eq!(issues[1].kind, "dimensionless");
        assert_eq!(issues[1].force, "thermal");
    }

    #[test]
    fn fp_tool_dimensionless_force_line() {
        let mut g = test_gate();
        let args = r#"{"filePath":"phi/x.φ","newString":"field share share gaussian-inverse-square thermal 1 86400 0.0 0.0\n"}"#;
        let v = g.check_tool_call("write", args).unwrap();
        assert_eq!(v.rule, "dimensionless-force");
    }

    #[test]
    fn dimensionless_one_follows_the_force_registry() {
        let mut g = test_gate();
        let args = r#"{"filePath":"phi/x.φ","newString":"field share share gaussian-inverse-square diffusion 1 86400 0.0 0.0\n"}"#;
        assert!(g.check_tool_call("write", args).is_none());
    }

    #[test]
    fn fn_clean_tool_passes() {
        let mut g = test_gate();
        let args = r#"{"filePath":"src/x.rs","newString":"pub fn f() -> f64 { 1.0 }"}"#;
        assert!(g.check_tool_call("edit", args).is_none());
    }

    #[test]
    fn ledger_grows_on_violation() {
        let mut g = test_gate();
        let _ = fs::remove_file("/tmp/commit_gate_test_ledger.φ");
        let before = g.violations;
        g.record_violation("zero-fabrication", "0.0 without declaration");
        assert_eq!(g.violations, before + 1);
        let text = fs::read_to_string("/tmp/commit_gate_test_ledger.φ").unwrap();
        assert!(text.contains("zero-fabrication"));
        let _ = fs::remove_file("/tmp/commit_gate_test_ledger.φ");
    }

    #[test]
    fn register_contradiction_is_hard() {
        let mut g = test_gate();
        g.register.push(RegisterValue {
            anchor: "the measured peak of the band sits at".to_string(),
            value: 19.7,
            unit: "s".to_string(),
        });
        let v = g
            .check_text("the measured peak of the band sits at 21.3 s")
            .unwrap();
        assert_eq!(v.rule, "register-contradiction");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn register_match_passes() {
        let mut g = test_gate();
        g.register.push(RegisterValue {
            anchor: "the measured peak of the band sits at".to_string(),
            value: 19.7,
            unit: "s".to_string(),
        });
        assert!(
            g.check_text("the measured peak of the band sits at 19.7 s")
                .is_none()
        );
    }

    #[test]
    fn fp_tool_root_markdown_is_not_a_home() {
        let mut g = test_gate();
        for root_doc in [
            r###"{"filePath":"handover.md","newString":"# offen"}"###,
            r###"{"filePath":"granit.md","newString":"## A = A"}"###,
            r###"{"filePath":"LIESMICH.md","newString":"# lies"}"###,
        ] {
            let v = g.check_tool_call("edit", root_doc).unwrap();
            assert_eq!(v.rule, "canonical-doc-home");
            assert_eq!(v.severity, Severity::Hard);
        }
    }

    #[test]
    fn fn_tool_canonical_homes_pass() {
        let mut g = test_gate();
        for ok in [
            r###"{"filePath":"docs/handover/handover-2026-09-09-te-atom-4.md","newString":"# offen"}"###,
            r###"{"filePath":"docs/granit.md","newString":"## A = A"}"###,
            r###"{"filePath":"docs/projects/auftrag-beispiel.md","newString":"# lose"}"###,
            r##"{"filePath":"AGENTS.md","newString":"# omegaflow"}"##,
            r##"{"filePath":"README.md","newString":"# omegaflow"}"##,
            r##"{"filePath":"SECURITY.md","newString":"# responsible use"}"##,
            r###"{"filePath":"src/handover_template.md","newString":"## title"}"###,
        ] {
            assert!(
                g.check_tool_call("edit", ok).is_none(),
                "clean fixture: {ok}"
            );
        }
    }

    #[test]
    fn fp_tool_branch_model_named_is_blocked() {
        let mut g = test_gate();
        for word in &vocab().single_path {
            let args = tool_args("src/x.rs", word);
            let v = g.check_tool_call("edit", &args).unwrap();
            assert_eq!(v.rule, "single-path");
            assert_eq!(v.severity, Severity::Hard);
        }
    }

    #[test]
    fn fn_tool_plain_code_passes_single_path() {
        let mut g = test_gate();
        for ok in [
            tool_args("src/x.rs", "if cond { a } else { b }"),
            tool_args("docs/concepts/x.md", &fx("single_path_clean")),
        ] {
            assert!(
                g.check_tool_call("edit", &ok).is_none(),
                "clean fixture: {ok}"
            );
        }
    }

    #[test]
    fn fp_tool_template_slang_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("template_slang_code"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "template-slang");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_measure_step_without_due_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("measure_step_fail")).unwrap();
        assert_eq!(v.rule, "measure-step");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_measure_step_with_due_passes() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("measure_step_clean")).is_none());
    }

    #[test]
    fn fp_deferral_next_dispatch_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("deferral_next_dispatch")).unwrap();
        assert_eq!(v.rule, "deferral");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_deferral_dispatchbar_not_built_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("deferral_dispatchbar_not_built")).unwrap();
        assert_eq!(v.rule, "deferral");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_deferral_sofort_clean() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("deferral_sofort_clean")).is_none());
    }

    #[test]
    fn fp_consent_send_flagged() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("consent_send"));
        assert!(findings.iter().any(|v| v.rule == "consent-act"));
        assert!(findings.iter().all(|v| v.severity == Severity::Soft));
    }

    #[test]
    fn fp_consent_http_write_flagged() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("consent_http_write"));
        assert!(findings.iter().any(|v| v.rule == "consent-act"));
    }

    #[test]
    fn fp_consent_submission_flagged() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("consent_submission"));
        assert!(findings.iter().any(|v| v.rule == "consent-act"));
    }

    #[test]
    fn fn_consent_get_passes() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("consent_get"));
        assert!(findings.iter().all(|v| v.rule != "consent-act"));
    }

    #[test]
    fn fn_consent_dry_run_passes() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("consent_dry_run"));
        assert!(findings.iter().all(|v| v.rule != "consent-act"));
    }

    #[test]
    fn fp_human_threshold_send_without_word() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("human_threshold_send"));
        assert!(findings.iter().any(|v| v.rule == "human-threshold"));
        let args = format!(r#"{{"command":"{}"}}"#, fx("human_threshold_send"));
        let v = g.check_tool_call("bash", &args).unwrap();
        assert_eq!(v.rule, "human-threshold");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_human_threshold_dry_run_passes() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("human_threshold_dry_run"));
        assert!(findings.iter().all(|v| v.rule != "human-threshold"));
    }

    #[test]
    fn fn_human_threshold_with_word_passes() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("human_threshold_with_word"));
        assert!(findings.iter().all(|v| v.rule != "human-threshold"));
    }

    #[test]
    fn fp_pii_private_mail_domain_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("pii_mail_domain")).unwrap();
        assert_eq!(v.rule, "pii");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_pii_home_path_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("pii_home_path")).unwrap();
        assert_eq!(v.rule, "pii");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_pii_role_address_passes() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("pii_role_address")).is_none());
    }

    #[test]
    fn fp_pii_person_mailbox_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("pii_person_mailbox")).unwrap();
        assert_eq!(v.rule, "pii");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_pii_ci_home_passes() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("pii_ci_home")).is_none());
    }

    #[test]
    fn fp_pii_device_mac_blocked() {
        let mut g = test_gate();
        let v = g.check_text(&fx("pii_device_mac")).unwrap();
        assert_eq!(v.rule, "pii");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fp_pii_device_mac_path_blocked() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("pii_device_mac_path")).is_some());
    }

    #[test]
    fn fn_pii_device_mac_placeholder_passes() {
        let mut g = test_gate();
        assert!(g.check_text(&fx("pii_device_mac_placeholder")).is_none());
    }

    #[test]
    fn fn_pii_device_mac_underscore_placeholder_passes() {
        let mut g = test_gate();
        assert!(
            g.check_text(&fx("pii_device_mac_underscore_placeholder"))
                .is_none()
        );
    }

    #[test]
    fn fn_pii_clean_text_passes() {
        let mut g = test_gate();
        assert!(
            g.check_text("the field carries the measured series; the gate holds")
                .is_none()
        );
    }

    #[test]
    fn fp_tool_pii_markers_blocked() {
        let mut g = test_gate();
        for marker in &vocab().pii {
            let args = tool_args("src/x.rs", marker);
            let v = g.check_tool_call("edit", &args).unwrap();
            assert_eq!(v.rule, "pii", "marker {} not blocked", marker);
            assert_eq!(v.severity, Severity::Hard);
        }
    }

    #[test]
    fn fp_tool_pii_home_path_blocked() {
        let mut g = test_gate();
        let args = tool_args("src/x.rs", &fx("pii_home_path"));
        let v = g.check_tool_call("edit", &args).unwrap();
        assert_eq!(v.rule, "pii");
        assert_eq!(v.severity, Severity::Hard);
    }

    #[test]
    fn fn_tool_pii_ci_home_passes() {
        let mut g = test_gate();
        let args = tool_args(".github/workflows/x.yml", &fx("pii_ci_home"));
        assert!(g.check_tool_call("edit", &args).is_none());
    }

    #[test]
    fn fp_input_pii_collected() {
        let mut g = test_gate();
        let findings = g.check_input(&fx("pii_mail_domain"));
        assert!(findings.iter().any(|v| v.rule == "pii"));
        assert!(findings.iter().all(|v| v.severity == Severity::Soft));
    }

    #[test]
    fn fp_tool_bash_consent_write_flagged() {
        let mut g = test_gate();
        let args = format!(r#"{{"command":"{}"}}"#, fx("consent_http_write"));
        let v = g.check_tool_call("bash", &args).unwrap();
        assert_eq!(v.rule, "consent-act");
        assert_eq!(v.severity, Severity::Soft);
    }

    #[test]
    fn fn_tool_bash_get_passes() {
        let mut g = test_gate();
        let args = format!(r#"{{"command":"{}"}}"#, fx("consent_get"));
        assert!(g.check_tool_call("bash", &args).is_none());
    }

    #[test]
    fn fn_prose_note_256_chars_passes() {
        let line = format!("note {}", "x".repeat(PHI_NOTE_MAX - "note ".len()));
        assert_eq!(line.chars().count(), PHI_NOTE_MAX);
        assert!(prose_violation(&line).is_none());
    }

    #[test]
    fn fp_prose_note_257_chars_blocked() {
        let line = format!("note {}", "x".repeat(PHI_NOTE_MAX + 1 - "note ".len()));
        assert_eq!(line.chars().count(), PHI_NOTE_MAX + 1);
        assert_eq!(prose_violation(&line), Some("phi-note-length"));
    }

    #[test]
    fn fp_prose_comment_line_blocked() {
        assert_eq!(prose_violation("# comment"), Some("phi-register-comment"));
        assert_eq!(
            prose_violation("# --- section ---"),
            Some("phi-register-comment")
        );
    }

    #[test]
    fn fn_prose_clean_line_passes() {
        assert!(prose_violation("note prosa bleibt kurz").is_none());
        assert!(prose_violation("url https://example.org").is_none());
        assert!(prose_violation("").is_none());
    }

    #[test]
    fn fn_register_classes_are_declared_and_prose_is_scoped_to_sources() {
        let classes = register_classes();
        assert_eq!(classes.len(), 11);
        assert!(classes.iter().any(|p| p == "phi/measurements.φ"));
        assert!(classes.iter().any(|p| p == "phi/instruments.φ"));
        assert!(classes.iter().any(|p| p == "phi/documents.φ"));
        assert!(classes.iter().any(|p| p == "phi/dust-maske.φ"));
        assert!(classes.iter().any(|p| p == "phi/documents.φ"));
        assert!(!classes.iter().any(|p| p == "phi/witnesses.φ"));
        assert!(!classes.iter().any(|p| p == "phi/canon.φ"));
        assert!(prose_violation_for("phi/documents.φ", "# kopf").is_none());
        assert_eq!(
            prose_violation_for("phi/measurements.φ", "# kopf"),
            Some("phi-register-comment")
        );
    }

    #[test]
    fn fp_prose_fixtures_carry_the_two_kinds() {
        assert_eq!(
            prose_violation(&fx("phi_register_note_over_256")),
            Some("phi-note-length")
        );
        assert_eq!(
            prose_violation(&fx("phi_register_comment")),
            Some("phi-register-comment")
        );
    }

    #[test]
    fn fp_sources_note_blocked_other_registers_kept() {
        assert_eq!(
            prose_violation_for("phi/measurements.φ", &fx("phi_sources_note")),
            Some("phi-sources-note")
        );
    }

    #[test]
    fn fp_sources_decline_token_closed_set() {
        assert_eq!(
            prose_violation_for("phi/measurements.φ", &fx("phi_sources_decline_valid")),
            None
        );
        assert_eq!(
            prose_violation_for("phi/measurements.φ", &fx("phi_sources_decline_bad_token")),
            Some("phi-sources-decline-token")
        );
        assert_eq!(
            prose_violation_for("phi/measurements.φ", "decline commercial"),
            Some("phi-sources-decline-token")
        );
    }

    #[test]
    fn fp_unbacked_mirror_requires_basis() {
        let bare = ["url https://github.com/omegaflow/sources/releases/download/tag/a.bin"];
        assert_eq!(unbacked_mirror_violations(&bare).len(), 1);
        let origin = [
            "url https://github.com/omegaflow/sources/releases/download/tag/a.bin",
            "origin https://example.org/x",
        ];
        assert!(unbacked_mirror_violations(&origin).is_empty());
        let terms = [
            "url https://github.com/omegaflow/sources/releases/download/tag/b.bin",
            "terms CC BY-NC-SA",
        ];
        assert!(unbacked_mirror_violations(&terms).is_empty());
        let body_bare = [
            "url https://github.com/omegaflow/sources/releases/download/openneuro.org/x.bin",
            "origin https://openneuro.org/crn/graphql",
        ];
        assert_eq!(unbacked_mirror_violations(&body_bare).len(), 1);
        let body_ok = [
            "url https://github.com/omegaflow/sources/releases/download/openneuro.org/x.bin",
            "origin https://openneuro.org/crn/graphql",
            "terms CC0 https://openneuro.org/datasets/ds005034",
        ];
        assert!(unbacked_mirror_violations(&body_ok).is_empty());
    }

    #[test]
    fn fp_ingest_terms_absent_requires_a_licence() {
        let ingest_bare = [
            "url https://example.org/x.cdf",
            "format cdf",
            "witness presence",
        ];
        assert_eq!(ingest_terms_absent_violations(&ingest_bare, None).len(), 1);
        let ingest_terms = [
            "url https://example.org/x.cdf",
            "terms erg-sc-rules-of-the-road https://example.org/licence",
            "format cdf",
        ];
        assert!(ingest_terms_absent_violations(&ingest_terms, None).is_empty());
        let field_bare = [
            "url https://example.org/y",
            "hapi ktemp=ktemp",
            "field ktemp ktemp inverse-square thermal k 3600 0.0 0.0",
        ];
        assert_eq!(ingest_terms_absent_violations(&field_bare, None).len(), 1);
        let reference = [
            "url https://data.hawc-observatory.org/datasets/3hwc-survey/3HWC.yaml",
            "witness s2-direction",
            "record sky1",
            "force em",
            "no-sampling",
        ];
        assert!(ingest_terms_absent_violations(&reference, None).is_empty());
    }

    #[test]
    fn fp_doc_open_marker_gate_contract() {
        assert!(doc_open_marker_line("offener Punkt: noch zu bauen"));
        assert!(doc_open_marker_line("Naechster Schritt: bauen"));
        assert!(doc_open_marker_line("**Braucht:** pending"));
        assert!(!doc_open_marker_line("fertig gebaut, gruen"));
        assert!(!doc_open_marker_line(
            "this is not `pending`, it is a register duty."
        ));
        assert!(!doc_open_marker_line(
            "An expired entry is `pending` with a due, never a copy."
        ));
        assert!(!doc_open_marker_line(
            "the work is *done or genuinely blocked*, not a substitute"
        ));
        assert!(doc_open_marker_line("blocked account: needs a key"));
        assert_eq!(DOC_OPEN_MARKERS.len(), 11);
        assert!(!DOC_OPEN_MARKERS.contains(&"descoped"));
    }

    #[test]
    fn fn_register_classes_hold_registers_not_canon() {
        let classes = register_classes();
        assert_eq!(classes.len(), 1);
        assert!(classes.iter().any(|p| p == "phi/measurements.φ"));
        assert!(!classes.iter().any(|p| p == "phi/witnesses.φ"));
        assert!(!classes.iter().any(|p| p == "phi/canon.φ"));
        assert!(!classes.iter().any(|p| p.starts_with("phi/pipeline/")));
    }

    fn point(
        status: &str,
        bindung: &str,
        trigger: &str,
        lage: &str,
        blockade: &str,
        braucht: &str,
    ) -> String {
        format!(
            "## Offen\n\n### P\n- **Status:** {} | **Bindung:** {}\n- **Trigger:** {}\n- **Lage:** {}\n- **Blockade:** {}\n- **Braucht:** {}\n",
            status, bindung, trigger, lage, blockade, braucht
        )
    }

    #[test]
    fn fp_status_proof_wartend_ohne_trigger_beleg() {
        let v = status_proof_violations(&fx("status_proof_wartend-ohne-trigger-beleg"));
        assert!(v.iter().any(|(_, r, _)| r == "wartend-ohne-trigger-beleg"));
    }

    #[test]
    fn fp_status_proof_blockade_keine() {
        let v = status_proof_violations(&fx("status_proof_blockade-keine"));
        assert!(v.iter().any(|(_, r, _)| r == "blockade-keine"));
    }

    #[test]
    fn fp_status_proof_akt_ohne_wort_trigger() {
        let v = status_proof_violations(&fx("status_proof_akt-ohne-wort-trigger"));
        assert!(v.iter().any(|(_, r, _)| r == "akt-ohne-wort-trigger"));
    }

    #[test]
    fn fp_status_proof_termin_ohne_datum() {
        let v = status_proof_violations(&fx("status_proof_termin-ohne-datum"));
        assert!(v.iter().any(|(_, r, _)| r == "termin-ohne-datum"));
    }

    #[test]
    fn fp_status_proof_descoped_ohne_befund() {
        let v = status_proof_violations(&fx("status_proof_descoped-ohne-befund"));
        assert!(v.iter().any(|(_, r, _)| r == "descoped-ohne-befund"));
    }

    #[test]
    fn fp_status_proof_lage_unstamped() {
        let h = point("eigen", "eigen", "sofort", "offen", "keine", "step");
        let v = status_proof_violations(&h);
        assert!(v.iter().any(|(_, r, _)| r == "lage-unstamped"));
    }

    #[test]
    fn fn_status_proof_wartend_with_trigger_beleg() {
        let h = point(
            "wartend",
            "eigen",
            "due on 2026-09-30",
            "offen (gemessen 2026-09-25 via sgrep)",
            "keine",
            "step",
        );
        assert!(status_proof_violations(&h).is_empty());
    }

    #[test]
    fn fn_status_proof_blockiert_with_real_blockade() {
        let h = point(
            "blockiert",
            "eigen",
            "sofort",
            "offen (gemessen 2026-09-25 via sgrep)",
            "arXiv-Edge",
            "step",
        );
        assert!(status_proof_violations(&h).is_empty());
    }

    #[test]
    fn fn_status_proof_operator_gebunden_with_wort_field() {
        let h = "## Offen\n\n### P\n- **Status:** operator-gebunden | **Bindung:** operator\n- **Trigger:** sofort\n- **Lage:** offen (gemessen 2026-09-25 via sgrep)\n- **Blockade:** the operator word\n- **Braucht:** operator word\n- **Wort:** send | 2026-09-25 | operator\n";
        assert!(status_proof_violations(h).is_empty());
    }

    #[test]
    fn fn_status_proof_termin_with_datum() {
        let h = point(
            "termin",
            "operator",
            "deadline 2026-10-01",
            "offen (gemessen 2026-09-25 via sgrep)",
            "keine",
            "step",
        );
        assert!(status_proof_violations(&h).is_empty());
    }

    #[test]
    fn fn_status_proof_descoped_with_befund() {
        let h = point(
            "descoped",
            "eigen",
            "—",
            "offen (gemessen 2026-09-25 via sgrep)",
            "keine",
            "—",
        );
        assert!(status_proof_violations(&h).is_empty());
    }

    #[test]
    fn fn_status_proof_lage_stamped() {
        let h = point(
            "eigen",
            "eigen",
            "sofort",
            "offen (gemessen 2026-09-25 via sgrep)",
            "keine",
            "step",
        );
        assert!(status_proof_violations(&h).is_empty());
    }

    #[test]
    fn fn_status_proof_skips_actor_headings() {
        let h = "## Offen\n\n### Line acts\n\n#### P\n- **Status:** eigen | **Bindung:** eigen\n- **Trigger:** sofort\n- **Lage:** offen (gemessen 2026-09-25 via sgrep)\n- **Blockade:** keine\n- **Braucht:** step\n";
        assert!(status_proof_violations(h).is_empty());
    }

    #[test]
    fn status_proof_reports_heading_line() {
        let h = "## Offen\n\n### Point X\n- **Status:** wartend | **Bindung:** eigen\n- **Trigger:** at some point\n- **Lage:** offen (gemessen 2026-09-25 via sgrep)\n- **Blockade:** keine\n- **Braucht:** step\n";
        let v = status_proof_violations(h);
        assert!(
            v.iter()
                .any(|(l, r, _)| *l == 3 && r == "wartend-ohne-trigger-beleg")
        );
    }

    #[test]
    fn fp_ereignis_account_ohne_folge() {
        let v =
            ereignis_folge_violations(&fx("ereignis_account"), None, None, Some("ses_folge_test"));
        assert!(v.iter().any(|(_, r, _)| r == "ereignis-ohne-folge"));
    }

    #[test]
    fn fn_ereignis_account_mit_blocked_folge() {
        let v = ereignis_folge_violations(
            &fx("ereignis_account"),
            None,
            Some(&fx("ereignis_blocked_folge")),
            Some("ses_folge_test"),
        );
        assert!(v.is_empty());
    }

    #[test]
    fn fp_ereignis_send_ohne_folge() {
        let v = ereignis_folge_violations(&fx("ereignis_send"), None, None, Some("ses_folge_test"));
        assert!(v.iter().any(|(_, r, _)| r == "ereignis-ohne-folge"));
    }

    #[test]
    fn fn_ereignis_send_mit_wartend_folge() {
        let v = ereignis_folge_violations(
            &fx("ereignis_send"),
            Some(&fx("ereignis_wartend_folge")),
            None,
            Some("ses_folge_test"),
        );
        assert!(v.is_empty());
    }

    #[test]
    fn fn_ereignis_wort_klasse_ohne_folge() {
        let v = ereignis_folge_violations(&fx("ereignis_wort"), None, None, Some("ses_folge_test"));
        assert!(v.is_empty());
    }

    #[test]
    fn fp_ereignis_ohne_gegenstand() {
        let v = ereignis_folge_violations(
            &fx("ereignis_ohne_gegenstand"),
            None,
            None,
            Some("ses_folge_test"),
        );
        assert!(v.iter().any(|(_, r, _)| r == "ereignis-ohne-gegenstand"));
    }

    #[test]
    fn fn_ereignis_fremde_session_wird_uebersprungen() {
        let e = "2026-09-28T17:05:00Z | ses_andere | future | account | moon.bao.ac.cn\n";
        let v = ereignis_folge_violations(e, None, None, Some("ses_folge_test"));
        assert!(v.is_empty());
    }

    #[test]
    fn fn_ereignis_ohne_session_name_wird_uebersprungen() {
        let v = ereignis_folge_violations(&fx("ereignis_account"), None, None, None);
        assert!(v.is_empty());
    }

    #[test]
    fn handover_line_owner_accepts_private_prefix() {
        assert_eq!(
            handover_line_owner("handover/handover-2026-09-30-future-folge158.md"),
            Some("future".to_string())
        );
        assert_eq!(
            handover_line_owner("docs/handover/handover-2026-09-30-future-folge158.md"),
            Some("future".to_string())
        );
    }

    #[test]
    fn fn_gate_burn_line_absent_blocked() {
        let path = "docs/handover/handover-2026-09-30-mountain-folge209.md";
        let content = "## Trigger\n\nsome text without a burn line\n";
        let v = check_handover_burn(path, content).expect("absent burn line must be blocked");
        assert_eq!(v.rule, "burn-line-absent");
    }

    #[test]
    fn fn_gate_burn_over_default_blocked() {
        let path = "docs/handover/handover-2026-09-30-future-folge158.md";
        let content = "## Burn: open 0.0 · close 0.2\n";
        let v = check_handover_burn(path, content).expect("close over default cap must be blocked");
        assert_eq!(v.rule, "burn-over-cap");
    }

    #[test]
    fn fn_gate_burn_declared_cap_with_reason_passes() {
        let path = "docs/handover/handover-2026-09-30-future-folge158.md";
        let content = "## Burn: open 0.0 · close 0.4 · cap 0.45 — Grund: novel parser\n";
        assert!(check_handover_burn(path, content).is_none());
    }

    #[test]
    fn fn_gate_burn_declared_cap_without_reason_blocked() {
        let path = "docs/handover/handover-2026-09-30-future-folge158.md";
        let content = "## Burn: open 0.0 · close 0.4 · cap 0.45\n";
        let v = check_handover_burn(path, content).expect("cap without reason must be blocked");
        assert_eq!(v.rule, "burn-cap-unreasoned");
    }

    #[test]
    fn fn_gate_burn_declared_cap_above_hard_blocked() {
        let path = "docs/handover/handover-2026-09-30-future-folge158.md";
        let content = "## Burn: open 0.0 · close 0.4 · cap 0.9 — Grund: x\n";
        let v = check_handover_burn(path, content).expect("cap above hard ceiling must be blocked");
        assert_eq!(v.rule, "burn-cap-above-hard");
    }

    #[test]
    fn fn_gate_burn_clean_passes() {
        let path = "docs/handover/handover-2026-09-30-future-folge158.md";
        let content = "## Burn: open 0.10 · close 0.11\n";
        assert!(check_handover_burn(path, content).is_none());
    }

    #[test]
    fn admitted_terms_reads_the_licences_table() {
        assert!(admitted_terms("CC-BY-4.0"));
        assert!(admitted_terms("cc-by-nc-4.0"));
        assert!(!admitted_terms("bgi-nc"), "declined in licences.tsv");
        assert!(!admitted_terms("no-license-stated"));
        assert!(!admitted_terms(""), "empty token is never admitted");
    }
}
