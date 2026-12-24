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

fn block_title(block: &str) -> String {
    if let Some(title) = block
        .lines()
        .find_map(|line| line.strip_prefix("title ").map(str::trim))
        .filter(|title| !title.is_empty())
    {
        return title.to_string();
    }
    if let Some(url) = block
        .lines()
        .find_map(|line| line.strip_prefix("accessURL ").map(str::trim))
        .filter(|url| !url.is_empty())
    {
        return url.to_string();
    }
    let first = block.lines().next().map(str::trim).unwrap_or("");
    first.to_string()
}

fn sort_release(text: &str) -> String {
    let mut blocks: Vec<&str> = text
        .split("\n\n")
        .filter(|block| !block.trim().is_empty())
        .collect();
    blocks.sort_by(|a, b| block_title(a).cmp(&block_title(b)));
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

fn block_key(block: &str) -> String {
    if let Some(title) = block
        .lines()
        .find_map(|line| line.strip_prefix("title "))
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        return title.to_string();
    }
    if let Some(u) = block
        .lines()
        .find_map(|line| line.strip_prefix("accessURL "))
    {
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
    let flush =
        |current: &mut Vec<String>, out: &mut String, blocks: &mut usize, excluded: &mut usize| {
            if current.is_empty() {
                return;
            }
            let is_copy = current.iter().any(|l| l == "format ephemeris_slice");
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

fn sources_text() -> String {
    let path = work_root().join("phi/sources.tsv");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("register_release: read {}: {e}", path.display());
            std::process::exit(2);
        }
    };
    let (built, rows, applied, notes) = build(&text);
    println!(
        "register_release: {rows} rows, {applied} corrections applied, {notes} notes dropped <- {}",
        path.display()
    );
    sort_release(&built)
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

    let full = sources_text();

    let target = match explicit {
        Some(p) => p,
        None => work_root().join("build/measurements.\u{03c6}"),
    };

    if check {
        let published = code_root().join("phi/measurements.\u{03c6}");
        match std::fs::read_to_string(&published) {
            Ok(p) => report(&full, &p, "published"),
            Err(_) => println!("register_release --check: {} absent", published.display()),
        }
        let work_phi = work_root().join("phi/measurements.\u{03c6}");
        match std::fs::read_to_string(&work_phi) {
            Ok(p) => report(&full, &p, "work"),
            Err(_) => println!("register_release --check: {} absent", work_phi.display()),
        }
        let previous = work_root().join("build/measurements.\u{03c6}");
        if let Ok(p) = std::fs::read_to_string(&previous) {
            report(&full, &p, "build");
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
        write_target(&published, &full);
        println!(
            "register_release: work {} and published {} ({} blocks)",
            work_phi.display(),
            published.display(),
            full.split("\n\n").filter(|b| !b.trim().is_empty()).count()
        );
        return;
    }

    write_target(&target, &full);
    println!(
        "register_release: {} blocks -> {}",
        full.split("\n\n").filter(|b| !b.trim().is_empty()).count(),
        target.display()
    );
}

fn jsonld_context() -> String {
    let path = work_root().join("bindend/context.jsonld");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("register_release: {}: {error}", path.display());
            std::process::exit(2);
        }
    };
    let document: serde_json::Value = match serde_json::from_str(&text) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("register_release: {} invalid JSON: {error}", path.display());
            std::process::exit(2);
        }
    };
    let Some(context) = document.get("@context") else {
        eprintln!("register_release: {} carries no @context", path.display());
        std::process::exit(2);
    };
    match serde_json::to_string(context) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("register_release: context encode: {error}");
            std::process::exit(2);
        }
    }
}

fn jsonld_series() {
    let full = sources_text();
    let mut out = String::from("{\n  \"@context\": ");
    out.push_str(&jsonld_context());
    out.push_str(",\n  \"@type\": \"dcat:Catalog\",\n  \"dcat:dataset\": [\n");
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
        if let Some(artifact) = line("title ").or_else(|| line("Dataset ")) {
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
        } else if let Some(anchor) = line("query ")
            .or_else(|| line("on "))
            .or_else(|| line("orbit "))
            .or_else(|| line("sky "))
            .or_else(|| line("at "))
        {
            obj.push_str(&format!(
                ", \"om:featureOfInterest\": {{\"@type\": \"sf:SamplingFeature\", \"dct:description\": \"{}\"}}",
                json_escape(&anchor)
            ));
        }
        if let Some(license) = line("license ").or_else(|| line("terms ")) {
            obj.push_str(&format!(", \"dct:license\": \"{}\"", json_escape(&license)));
        }
        if let Some(coverage) = line("temporal ").or_else(|| line("coverage ")) {
            obj.push_str(&format!(
                ", \"dct:temporal\": \"{}\"",
                json_escape(&coverage)
            ));
        }
        if let Some(interval) = line("temporalResolution ").or_else(|| line("interval ")) {
            obj.push_str(&format!(
                ", \"dcat:temporalResolution\": \"{}\"",
                json_escape(&interval)
            ));
        }
        if let Some(date) = lines.iter().find_map(|l| {
            l.split_whitespace()
                .find(|t| t.len() == 10 && t.as_bytes().get(4) == Some(&b'-'))
        }) {
            obj.push_str(&format!(", \"om:resultTime\": \"{}\"", json_escape(date)));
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
        Ok(()) => println!("register_release: {} series -> {}", n, target.display()),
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
    let full = sources_text();
    let mut entries: Vec<(String, Vec<String>)> = Vec::new();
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
        let Some(url) = line("accessURL ") else {
            continue;
        };
        let Some(key) = line("title ").or_else(|| line("Dataset ")) else {
            continue;
        };
        let mut dist: Vec<String> = Vec::new();
        if let Some(v) = line("mediaType ") {
            dist.push(format!("\"dcat:mediaType\": \"{}\"", json_escape(&v)));
        }
        if let Some(v) = line("license ").or_else(|| line("terms ")) {
            dist.push(format!("\"dct:license\": \"{}\"", json_escape(&v)));
        }
        if let Some(v) = line("publisher ").or_else(|| line("origin ")) {
            dist.push(format!("\"prov:wasAttributedTo\": \"{}\"", json_escape(&v)));
        }
        if let Some(v) = line("temporal ").or_else(|| line("coverage ")) {
            dist.push(format!("\"dct:temporal\": \"{}\"", json_escape(&v)));
        }
        dist.push(format!("\"dcat:accessURL\": \"{}\"", json_escape(&url)));
        dist.push(format!("\"dcat:downloadURL\": \"{}\"", json_escape(&url)));
        entries.push((key, dist));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::from("{\n  \"@context\": ");
    out.push_str(&jsonld_context());
    out.push_str(",\n  \"@type\": \"dcat:Catalog\",\n  \"dcat:dataset\": [\n");
    for (i, (key, dist)) in entries.iter().enumerate() {
        out.push_str(&format!(
            "    {{\"@id\": \"{}\", \"dct:identifier\": \"{}\", \"dcat:distribution\": {{{}}}}}{}\n",
            json_escape(key),
            json_escape(key),
            dist.join(", "),
            if i + 1 < entries.len() { "," } else { "" }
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
            entries.len(),
            target.display()
        ),
        Err(e) => {
            eprintln!("register_release: write {}: {e}", target.display());
            std::process::exit(2);
        }
    }
}

fn write_target(target: &std::path::Path, body: &str) {
    if let Some(parent) = target.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        eprintln!("register_release: mkdir {}: {e}", parent.display());
        std::process::exit(2);
    }
    if let Err(e) = std::fs::write(target, body) {
        eprintln!("register_release: write {}: {e}", target.display());
        std::process::exit(2);
    }
}
