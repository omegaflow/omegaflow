use std::path::PathBuf;

fn work_root() -> PathBuf {
    match std::env::var_os("OMEGAFLOW_WORK") {
        Some(w) => PathBuf::from(w),
        None => match std::env::var_os("HOME") {
            Some(h) => PathBuf::from(h).join("projects/omegaflow-work"),
            None => PathBuf::new(),
        },
    }
}

fn code_root() -> PathBuf {
    match std::env::var_os("OMEGAFLOW_CODE") {
        Some(w) => PathBuf::from(w),
        None => match std::env::var_os("HOME") {
            Some(h) => PathBuf::from(h).join("projects/omegaflow"),
            None => PathBuf::new(),
        },
    }
}

fn build(text: &str) -> (String, usize, usize, usize) {
    let mut lines: Vec<String> = Vec::new();
    let mut applied = 0usize;
    let mut rows = 0usize;
    let mut notes = 0usize;
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        if line.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 2 {
            rows += 1;
            lines.push(line.to_string());
            continue;
        }
        let original = cols.first().copied().unwrap_or("");
        if original == "original" {
            continue;
        }
        if original.trim().is_empty() && cols.get(1).map(|c| c.trim()).unwrap_or("").is_empty() {
            lines.push(String::new());
            continue;
        }
        rows += 1;
        let correction = cols.get(1).map(|c| c.trim()).unwrap_or("");
        let chosen = if correction.is_empty() {
            original
        } else {
            applied += 1;
            correction
        };
        if chosen == "note" || chosen.starts_with("note ") {
            notes += 1;
            continue;
        }
        lines.push(chosen.to_string());
    }
    (lines.join("\n") + "\n", rows, applied, notes)
}

fn block_key(block: &str) -> String {
    if let Some(u) = block.lines().find_map(|line| line.strip_prefix("accessURL ")) {
        return u.split_whitespace().next().unwrap_or("").to_string();
    }
    block
        .lines()
        .filter(|line| {
            !line.starts_with("wasQuotedFrom ")
                && !line.starts_with("accessURL ")
                && !line.starts_with("publisher ")
                && !line.starts_with("checksum ")
                && !line.starts_with("temporal ")
                && !line.trim().is_empty()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn blocks(text: &str) -> Vec<(String, String)> {
    text.split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .map(|b| (block_key(b), b.to_string()))
        .collect()
}

fn report(release: &str, published: &str, label: &str) {
    let r = blocks(release);
    let p = blocks(published);
    let rmap: std::collections::BTreeMap<&str, &str> =
        r.iter().map(|(u, b)| (u.as_str(), b.as_str())).collect();
    let pmap: std::collections::BTreeMap<&str, &str> =
        p.iter().map(|(u, b)| (u.as_str(), b.as_str())).collect();
    let mut same = 0usize;
    let mut differs = 0usize;
    for (u, b) in &rmap {
        match pmap.get(u) {
            Some(pb) if pb == b => same += 1,
            Some(_) => differs += 1,
            None => {}
        }
    }
    let only_release = rmap.keys().filter(|u| !pmap.contains_key(*u)).count();
    let only_published = pmap.keys().filter(|u| !rmap.contains_key(*u)).count();
    println!(
        "register_release --check {label}: release {} blocks, published {} — {same} identical, {differs} same url newer text, {only_release} only in release, {only_published} only published",
        rmap.len(),
        pmap.len()
    );
}

fn licence_admitted(token: &str) -> bool {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static str>> =
        std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        for line in include_str!("../../../../src/archivar/licences.tsv").lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() >= 2 {
                m.entry(p[0]).or_insert(p[1]);
            }
        }
        m
    });
    table.get(token).copied() == Some("admitted")
}

fn delivery_index() -> &'static std::collections::HashMap<String, std::collections::BTreeMap<String, String>> {
    static TABLE: std::sync::OnceLock<
        std::collections::HashMap<String, std::collections::BTreeMap<String, String>>,
    > = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        let path = work_root().join("phi/delivery.tsv");
        if let Ok(text) = std::fs::read_to_string(path) {
            for block in text.split("\n\n") {
                let Some(key) = block
                    .lines()
                    .find_map(|l| l.strip_prefix("Dataset ").map(|r| r.trim().to_string()))
                else {
                    continue;
                };
                let mut kv = std::collections::BTreeMap::new();
                for line in block.lines() {
                    let line = line.trim();
                    if line.starts_with("Dataset ") {
                        continue;
                    }
                    if let Some((key, value)) = line.split_once(char::is_whitespace) {
                        kv.insert(key.to_string(), value.trim().to_string());
                    }
                }
                m.insert(key, kv);
            }
        }
        m
    })
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn column_claims() -> &'static std::collections::HashMap<String, std::collections::HashSet<String>> {
    static TABLE: std::sync::OnceLock<
        std::collections::HashMap<String, std::collections::HashSet<String>>,
    > = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut m: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        let path = work_root().join("phi/documents.tsv");
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let Some(rest) = line.trim().strip_prefix("claim column ") else {
                    continue;
                };
                let mut parts = rest.splitn(4, ' ');
                let Some(name) = parts.next() else { continue };
                let Some(unit) = parts.next() else { continue };
                if parts.next().is_none() {
                    continue;
                }
                m.entry(normalize(name))
                    .or_default()
                    .insert(normalize(unit));
            }
        }
        m
    })
}

fn block_is_evidenced(block: &str) -> bool {
    let fields_ok = block
        .lines()
        .filter(|line| line.starts_with("observedProperty "))
        .all(|line| {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() < 4 {
                return false;
            }
            column_claims()
                .get(&normalize(p[2]))
                .map(|units| units.contains(&normalize(p[3])))
                .unwrap_or(false)
        });
    if !fields_ok {
        return false;
    }
    let has_field = block.lines().any(|line| {
        line.starts_with("observedProperty ")
            || line.starts_with("quantity ")
            || line.starts_with("first ")
            || line.starts_with("last ")
            || line.starts_with("lastrow ")
    });
    if !has_field {
        return false;
    }
    let terms = block
        .lines()
        .find(|line| line.starts_with("license "))
        .and_then(|line| line.split_whitespace().nth(1))
        .map(|t| t.to_string())
        .or_else(|| {
            let key = block
                .lines()
                .find_map(|line| line.strip_prefix("Dataset "))?
                .trim()
                .to_string();
            delivery_index()
                .get(&key)
                .and_then(|kv| kv.get("license"))
                .and_then(|v| v.split_whitespace().next())
                .map(|t| t.to_string())
        });
    let Some(terms) = terms else {
        return false;
    };
    if !licence_admitted(&terms) {
        return false;
    }
    let dated = block
        .lines()
        .filter(|line| {
            line.starts_with("observedProperty ")
                || line.starts_with("quantity ")
                || line.starts_with("procedure ")
                || line.starts_with("frequency ")
                || line.starts_with("license ")
        })
        .all(|line| {
            let prefix = format!("wasQuotedFrom {line}");
            block.lines().any(|seen| seen.starts_with(&prefix) && !seen.ends_with(" - -"))
        });
    if !dated {
        return false;
    }
    let has_sha = block.lines().any(|line| line.starts_with("checksum "));
    let has_artifact_sha = block
        .lines()
        .any(|line| line.starts_with("Dataset ") && line.contains("checksum="));
    let artifact_sha_in_delivery = block.lines().any(|line| {
        let Some(key) = line.strip_prefix("Dataset ") else {
            return false;
        };
        if key.contains('=') {
            return false;
        }
        delivery_index()
            .get(key.trim())
            .map(|kv| kv.contains_key("checksum"))
            .unwrap_or(false)
    });
    let live = ["schema ", "sample ", "ts "]
        .iter()
        .all(|prefix| block.lines().any(|line| line.starts_with(prefix)));
    has_sha || has_artifact_sha || artifact_sha_in_delivery || live
}

fn expand_artifacts(text: &str, require_evidence: bool) -> String {
    let mut out = String::new();
    for block in text.split("\n\n") {
        if block.trim().is_empty() {
            continue;
        }
        if require_evidence && !block_is_evidenced(block) {
            continue;
        }
        let mut body: Vec<String> = Vec::new();
        let mut artifacts: Vec<std::collections::BTreeMap<String, String>> = Vec::new();
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("Dataset ") {
                let mut kv = std::collections::BTreeMap::new();
                for token in rest.split_whitespace() {
                    if let Some((key, value)) = token.split_once('=') {
                        kv.insert(key.to_string(), value.to_string());
                    }
                }
                if kv.is_empty() {
                    if let Some(d) = delivery_index().get(rest.trim()) {
                        kv = d.clone();
                    }
                }
                artifacts.push(kv);
            } else if !line.starts_with("accessURL ")
                && !line.starts_with("checksum ")
                && !line.starts_with("temporal ")
                && !line.starts_with("publisher ")
            {
                body.push(line.to_string());
            }
        }
        for line in &body {
            out.push_str(line);
            out.push('\n');
        }
        for artifact in &artifacts {
            if let Some(url) = artifact.get("accessURL") {
                out.push_str(&format!("accessURL {url}\n"));
            }
            if let Some(sha) = artifact.get("checksum") {
                out.push_str(&format!("checksum {sha}\n"));
            }
            if let Some(origin) = artifact.get("publisher") {
                out.push_str(&format!("publisher {origin}\n"));
            }
            if let Some(coverage) = artifact.get("temporal") {
                out.push_str(&format!("temporal {coverage}\n"));
            }
            if let Some(terms) = artifact.get("license") {
                out.push_str(&format!("license {terms}\n"));
            }
        }
        out.push('\n');
    }
    out
}


fn publish_ephemerides(publish: bool, explicit: Option<PathBuf>) {
    let src = work_root().join("phi/ephemerides.tsv");
    let text = match std::fs::read_to_string(&src) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("register_release: read {}: {e}", src.display());
            std::process::exit(2);
        }
    };
    let mut out = String::new();
    let mut blocks = 0usize;
    let mut excluded = 0usize;
    let mut current: Vec<String> = Vec::new();
    let flush = |current: &mut Vec<String>, out: &mut String, blocks: &mut usize, excluded: &mut usize| {
        if current.is_empty() {
            return;
        }
        let is_copy = current.iter().any(|l| l == "format ephemeris_eph2");
        if is_copy {
            out.push_str(&current.join("\n"));
            out.push_str("\n\n");
            *blocks += 1;
        } else {
            *excluded += 1;
        }
        current.clear();
    };
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        if line.trim().is_empty() {
            flush(&mut current, &mut out, &mut blocks, &mut excluded);
            continue;
        }
        current.push(line.to_string());
    }
    flush(&mut current, &mut out, &mut blocks, &mut excluded);
    let target = if publish {
        if std::env::var_os("OMEGAFLOW_REGISTER_RELEASE").is_none() {
            eprintln!(
                "register_release: --publish needs OMEGAFLOW_REGISTER_RELEASE — the register is written by the release step alone"
            );
            std::process::exit(2);
        }
        code_root().join("phi/ephemerides.\u{03c6}")
    } else {
        match explicit {
            Some(p) => p,
            None => work_root().join("build/ephemerides.\u{03c6}"),
        }
    };
    if let Some(dir) = target.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        eprintln!("register_release: mkdir {}: {e}", dir.display());
        std::process::exit(2);
    }
    if let Err(e) = std::fs::write(&target, &out) {
        eprintln!("register_release: write {}: {e}", target.display());
        std::process::exit(2);
    }
    println!(
        "register_release: ephemerides — {blocks} copies, {excluded} without a copy left out, {} bytes -> {}",
        out.len(),
        target.display()
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let publish = args.iter().any(|a| a == "--publish");
    let check = args.iter().any(|a| a == "--check");
    let register = match args.iter().position(|a| a == "--register") {
        Some(i) => match args.get(i + 1) {
            Some(v) => v.clone(),
            None => {
                eprintln!("register_release: --register needs a name");
                std::process::exit(2);
            }
        },
        None => String::from("measurements"),
    };
    let skip: Vec<usize> = match args.iter().position(|a| a == "--register") {
        Some(i) => vec![i, i + 1],
        None => Vec::new(),
    };
    let explicit: Option<PathBuf> = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && !skip.contains(i))
        .map(|(_, a)| PathBuf::from(a));

    if register == "ephemerides" {
        publish_ephemerides(publish, explicit);
        return;
    }

    if args.iter().any(|a| a == "--om") {
        jsonld_series();
        return;
    }
    if args.iter().any(|a| a == "--jsonld") {
        jsonld_delivery();
        return;
    }

    let work = work_root().join("phi/measurements.tsv");
    let text = match std::fs::read_to_string(&work) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("register_release: read {}: {e}", work.display());
            std::process::exit(2);
        }
    };
    let (built, rows, applied, notes) = build(&text);
    let body = expand_artifacts(&built, true);
    let full = expand_artifacts(&built, false);

    let target = match explicit {
        Some(p) => p,
        None => work_root().join("build/measurements.\u{03c6}"),
    };

    if check {
        let published = code_root().join("phi/measurements.\u{03c6}");
        match std::fs::read_to_string(&published) {
            Ok(p) => report(&body, &p, "published"),
            Err(_) => println!("register_release --check: {} absent", published.display()),
        }
        let work_phi = work_root().join("phi/measurements.\u{03c6}");
        match std::fs::read_to_string(&work_phi) {
            Ok(p) => report(&full, &p, "work"),
            Err(_) => println!("register_release --check: {} absent", work_phi.display()),
        }
        let previous = work_root().join("build/measurements.\u{03c6}");
        if let Ok(p) = std::fs::read_to_string(&previous) {
            report(&body, &p, "build");
        }
        if !publish {
            return;
        }
    }

    if publish {
        if std::env::var_os("OMEGAFLOW_REGISTER_RELEASE").is_none() {
            eprintln!(
                "register_release: --publish needs OMEGAFLOW_REGISTER_RELEASE — the register is written by the release step alone"
            );
            std::process::exit(2);
        }
        let work_phi = work_root().join("phi/measurements.\u{03c6}");
        write_target(&work_phi, &full);
        let published = code_root().join("phi/measurements.\u{03c6}");
        write_target(&published, &body);
        println!(
            "register_release: {rows} rows, {applied} corrections applied, {notes} notes dropped -> work {} ({} blocks), published {} ({} blocks)",
            work_phi.display(),
            full.split("\n\n").filter(|b| !b.trim().is_empty()).count(),
            published.display(),
            body.split("\n\n").filter(|b| !b.trim().is_empty()).count()
        );
        return;
    }

    write_target(&target, &body);
    println!(
        "register_release: {rows} rows, {applied} corrections applied, {notes} notes dropped -> {}",
        target.display()
    );
}

fn jsonld_series() {
    let work = work_root().join("phi/measurements.tsv");
    let text = match std::fs::read_to_string(&work) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("register_release: read {}: {e}", work.display());
            std::process::exit(2);
        }
    };
    let (built, _, _, _) = build(&text);
    let full = expand_artifacts(&built, false);
    let mut out = String::from(
        "{\n  \"@context\": {\n    \"om\": \"http://www.opengis.net/om/2.0/\",\n    \"sf\": \"http://www.opengis.net/ont/sf#\",\n    \"dcat\": \"http://www.w3.org/ns/dcat#\",\n    \"dct\": \"http://purl.org/dc/terms/\",\n    \"prov\": \"http://www.w3.org/ns/prov#\",\n    \"spdx\": \"http://spdx.org/rdf/terms#\"\n  },\n  \"@type\": \"dcat:Catalog\",\n  \"dcat:dataset\": [\n",
    );
    let mut n = 0usize;
    let mut first = true;
    for block in full.split("\n\n") {
        if block.trim().is_empty() {
            continue;
        }
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        let line = |head: &str| {
            lines
                .iter()
                .find(|l| l.starts_with(head))
                .map(|l| l[head.len()..].trim().to_string())
        };
        let mut fields: Vec<String> = Vec::new();
        for l in &lines {
            if let Some(rest) = l.strip_prefix("observedProperty ") {
                let p: Vec<&str> = rest.split_whitespace().collect();
                if p.len() < 3 {
                    continue;
                }
                let id = if p[0].contains(':') {
                    format!("\"@id\": \"{}\", ", json_escape(p[0]))
                } else {
                    String::new()
                };
                fields.push(format!(
                    "{{{}\"dct:identifier\": \"{}\", \"name\": \"{}\", \"unit\": \"{}\"}}",
                    id,
                    json_escape(p[0]),
                    json_escape(p[1]),
                    json_escape(p[2])
                ));
            }
        }
        if fields.is_empty() {
            continue;
        }
        let mut obj = String::from("{");
        if let Some(artifact) = line("Dataset ") {
            obj.push_str(&format!("\"@id\": \"{}\", ", json_escape(&artifact)));
        }
        obj.push_str(&format!(
            "\"@type\": [\"dcat:Dataset\", \"om:ObservationCollection\"], \"om:observedProperty\": [{}]",
            fields.join(", ")
        ));
        if let Some(instrument) = line("procedure ") {
            obj.push_str(&format!(
                ", \"om:procedure\": {{\"dct:identifier\": \"{}\"}}",
                json_escape(&instrument)
            ));
        }
        if let Some(station) = line("station ") {
            obj.push_str(&format!(
                ", \"om:featureOfInterest\": {{\"@type\": \"sf:SamplingFeature\", \"dct:identifier\": \"{}\"}}",
                json_escape(&station)
            ));
        } else if let Some(anchor) = line("query ").or_else(|| line("on ")).or_else(|| line("orbit ")).or_else(|| line("sky ")).or_else(|| line("at ")) {
            obj.push_str(&format!(
                ", \"om:featureOfInterest\": {{\"@type\": \"sf:SamplingFeature\", \"dct:description\": \"{}\"}}",
                json_escape(&anchor)
            ));
        }
        let mut dist: Vec<String> = Vec::new();
        if let Some(url) = line("accessURL ") {
            dist.push(format!("\"dcat:accessURL\": \"{}\"", json_escape(&url)));
        }
        if let Some(terms) = line("license ") {
            dist.push(format!("\"dct:license\": \"{}\"", json_escape(&terms)));
        }
        if let Some(sha) = line("checksum ") {
            dist.push(format!("\"spdx:checksum\": \"{}\"", json_escape(&sha)));
        }
        if !dist.is_empty() {
            obj.push_str(&format!(", \"dcat:distribution\": {{{}}}", dist.join(", ")));
        }
        if let Some(compiler) = line("compiler ") {
            obj.push_str(&format!(
                ", \"prov:wasGeneratedBy\": {{\"@id\": \"{}\"}}",
                json_escape(&compiler)
            ));
        }
        if let Some(origin) = line("publisher ") {
            obj.push_str(&format!(", \"dct:source\": \"{}\"", json_escape(&origin)));
        }
        if let Some(coverage) = line("temporal ") {
            obj.push_str(&format!(
                ", \"dct:temporal\": \"{}\"",
                json_escape(&coverage)
            ));
        }
        if let Some(interval) = line("interval ") {
            obj.push_str(&format!(", \"dcat:frequency\": \"{}\"", json_escape(&interval)));
        }
        if let Some(date) = lines.iter().find_map(|l| {
            l.split_whitespace()
                .find(|t| t.len() == 10 && t.as_bytes().get(4) == Some(&b'-'))
        }) {
            obj.push_str(&format!(
                ", \"om:resultTime\": \"{}\"",
                json_escape(date)
            ));
        }
        if obj.ends_with(", ") {
            obj.truncate(obj.len() - 2);
        }
        obj.push('}');
        if !first {
            out.push_str(",\n");
        }
        out.push_str("    ");
        out.push_str(&obj);
        first = false;
        n += 1;
    }
    out.push_str("\n  ]\n}\n");
    let target = work_root().join("build/measurements.jsonld");
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::write(&target, &out) {
        Ok(()) => println!(
            "register_release: {} series -> {}",
            n,
            target.display()
        ),
        Err(e) => {
            eprintln!("register_release: write {}: {e}", target.display());
            std::process::exit(2);
        }
    }
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn jsonld_delivery() {
    let index = delivery_index();
    let mut keys: Vec<&String> = index.keys().collect();
    keys.sort();
    let mut out = String::from(
        "{\n  \"@context\": {\n    \"dcat\": \"http://www.w3.org/ns/dcat#\",\n    \"dct\": \"http://purl.org/dc/terms/\",\n    \"prov\": \"http://www.w3.org/ns/prov#\"\n  },\n  \"@type\": \"dcat:Catalog\",\n  \"dcat:dataset\": [\n",
    );
    for (i, key) in keys.iter().enumerate() {
        let kv = index.get(*key).expect("a delivery entry");
        let get = |name: &str| kv.get(name).cloned();
        let mut dist: Vec<String> = Vec::new();
        if let Some(v) = get("url") {
            dist.push(format!("\"dcat:accessURL\": \"{}\"", json_escape(&v)));
            dist.push(format!("\"dcat:downloadURL\": \"{}\"", json_escape(&v)));
        }
        if let Some(v) = get("mediaType") {
            dist.push(format!("\"dcat:mediaType\": \"{}\"", json_escape(&v)));
        }
        if let Some(v) = get("terms") {
            dist.push(format!("\"dct:license\": \"{}\"", json_escape(&v)));
        }
        if let Some(v) = get("origin") {
            dist.push(format!("\"prov:wasAttributedTo\": \"{}\"", json_escape(&v)));
        }
        if let Some(v) = get("coverage") {
            dist.push(format!("\"dct:temporal\": \"{}\"", json_escape(&v)));
        }
        out.push_str(&format!(
            "    {{\"@id\": \"{}\", \"dct:identifier\": \"{}\", \"dcat:distribution\": {{{}}}}}{}\n",
            json_escape(key),
            json_escape(key),
            dist.join(", "),
            if i + 1 < keys.len() { "," } else { "" }
        ));
    }
    out.push_str("  ]\n}\n");
    let target = work_root().join("build/delivery.jsonld");
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::write(&target, &out) {
        Ok(()) => println!(
            "register_release: {} distributions -> {}",
            keys.len(),
            target.display()
        ),
        Err(e) => {
            eprintln!("register_release: write {}: {e}", target.display());
            std::process::exit(2);
        }
    }
}

fn write_target(target: &std::path::Path, body: &str) {
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::write(target, body) {
        eprintln!("register_release: write {}: {e}", target.display());
        std::process::exit(2);
    }
}
