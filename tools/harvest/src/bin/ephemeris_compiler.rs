use omegaflow::bpc::BpcFile;
use omegaflow::ephemeris::{J2000_EPOCH, iau_angles_from_matrix, libration_matrix};
use omegaflow::fk::FkFile;
use omegaflow::lsk::days_from_civil;
use omegaflow::mat::matmul;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::Write;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;


#[derive(Clone)]
struct IndexEntry {
    url: String,
    name: String,
    family: String,
    size: u64,
    mtime: Option<u64>,
}

fn family_of(url: &str) -> &'static str {
    let name = url.rsplit('/').next().unwrap_or(url);
    if name == "gm_Horizons.pck" || name.starts_with("gm_") {
        return "gm";
    }
    if name == "naif0012.tls" || name.ends_with(".tls") {
        return "lsk";
    }
    if name.contains("dcom") || name.contains("dastcom") {
        return "dastcom";
    }
    if name.ends_with(".bsp") {
        if url.contains("/satellites/") {
            return "spk-satellites";
        }
        if url.contains("/planets/") {
            return "spk-planets";
        }
        return "spk";
    }
    if name.ends_with(".bpc") {
        return "bpc";
    }
    if name.ends_with(".bc") {
        return "ck";
    }
    if name.ends_with(".tpc") || name.ends_with(".ker") {
        return "pck-text";
    }
    if name.ends_with(".tf") {
        return "fk";
    }
    if name.ends_with(".tsc") {
        return "sclk";
    }
    if name.ends_with(".ck") {
        return "ck";
    }
    if name.ends_with(".ti") {
        return "ik";
    }
    if name.ends_with(".db") {
        return "dbk";
    }
    if name.ends_with(".ek") {
        return "ek";
    }
    if name.ends_with(".bds") {
        return "dsk";
    }
    if name.ends_with(".tm") {
        return "mk";
    }
    "misc"
}

fn fetch_text(url: &str) -> Option<String> {
    let out = Command::new("curl")
        .arg("-sSfL")
        .arg("--max-time")
        .arg("90")
        .arg("--retry")
        .arg("3")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

fn text_of(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        if c == '<' {
            in_tag = true;
            continue;
        }
        if c == '>' {
            in_tag = false;
            continue;
        }
        if !in_tag {
            out.push(c);
        }
    }
    out
}

fn extract_meta(after: &str) -> (u64, Option<u64>) {
    let cap = 400usize.min(after.len());
    let mut end = cap;
    while !after.is_char_boundary(end) {
        end -= 1;
    }
    let text = text_of(&after[..end]);
    let b = text.as_bytes();
    let mut mtime: Option<u64> = None;
    let mut size = 0u64;
    let mut date_end = 0usize;
    let mut i = 0;
    while i + 10 < b.len() {
        if b[i].is_ascii_digit() && b[i + 4] == b'-' && b[i + 7] == b'-' {
            let ok = text[i..i + 4].parse::<i64>().ok().is_some()
                && text[i + 5..i + 7].parse::<i64>().ok().is_some()
                && text[i + 8..i + 10].parse::<i64>().ok().is_some();
            if ok {
                let y: i64 = text[i..i + 4].parse().unwrap();
                let mo: i64 = text[i + 5..i + 7].parse().unwrap();
                let d: i64 = text[i + 8..i + 10].parse().unwrap();
                if let Some(days) = days_from_civil(y, mo, d) {
                    let mut stamp = days as u64 * 86400;
                    if i + 16 <= b.len() {
                        if let (Ok(h), Ok(mn)) = (
                            text[i + 11..i + 13].parse::<u64>(),
                            text[i + 14..i + 16].parse::<u64>(),
                        ) {
                            stamp += h * 3600 + mn * 60;
                        }
                    }
                    mtime = Some(stamp);
                }
                date_end = i + 16;
                break;
            }
        }
        i += 1;
    }
    let tail = if date_end > 0 {
        &text[date_end..]
    } else {
        &text[..]
    };
    for tok in tail.split_whitespace() {
        let upper = tok.to_uppercase();
        let (num, mult) = if let Some(n) = upper.strip_suffix('T') {
            (n, 1u64 << 40)
        } else if let Some(n) = upper.strip_suffix('G') {
            (n, 1u64 << 30)
        } else if let Some(n) = upper.strip_suffix('M') {
            (n, 1u64 << 20)
        } else if let Some(n) = upper.strip_suffix('K') {
            (n, 1u64 << 10)
        } else {
            (upper.as_str(), 1u64)
        };
        if num.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(v) = num.parse::<u64>() {
                size = v * mult;
                break;
            }
        }
    }
    (size, mtime)
}

fn parse_listing(base: &str, html: &str, files: &mut Vec<IndexEntry>, dirs: &mut Vec<String>) {
    let mut rest = html;
    while let Some(pos) = rest.find("href=\"") {
        rest = &rest[pos + 6..];
        let end = match rest.find('"') {
            Some(e) => e,
            None => break,
        };
        let href = &rest[..end];
        if href.starts_with('?') || href.starts_with('#') || href.starts_with('/') {
            continue;
        }
        if href == "../" || href == "./" || href.contains("Parent Directory") {
            continue;
        }
        let after = &rest[end..];
        let (size, mtime) = extract_meta(after);
        let name = href
            .split('?')
            .next()
            .unwrap_or(href)
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .replace("%20", " ");
        let full = if href.starts_with("http") {
            href.to_string()
        } else {
            format!("{}{}", base, href.replace(' ', "%20"))
        };
        if href.ends_with('/') {
            dirs.push(full);
        } else {
            let family = family_of(&full).to_string();
            files.push(IndexEntry {
                url: full,
                family,
                name,
                size,
                mtime,
            });
        }
    }
}

fn load_known_lines(out_path: &str) -> (HashSet<String>, HashSet<String>) {
    let mut dirs = HashSet::new();
    let mut files = HashSet::new();
    if let Ok(content) = std::fs::read_to_string(out_path) {
        for line in content.lines() {
            if let Some(url) = line.strip_prefix("dir ") {
                dirs.insert(url.trim().to_string());
            } else if let Some(rest) = line.strip_prefix("kernel ") {
                if let Some(url) = rest.split_whitespace().next() {
                    files.insert(url.to_string());
                }
            }
        }
    }
    (dirs, files)
}

fn crawl(roots: &[String], depth: usize, out_path: &str, delay_ms: u64, jobs: usize) {
    let (done_dirs, done_files) = load_known_lines(out_path);
    let done_dirs = Arc::new(done_dirs);
    let done_files = Arc::new(done_files);
    let queue = Arc::new(Mutex::new(VecDeque::new()));
    for r in roots {
        queue.lock().unwrap().push_back((r.clone(), 0usize));
    }
    let lines = Arc::new(Mutex::new(Vec::new()));
    let written = Arc::new(Mutex::new(HashSet::new()));
    let dead = Arc::new(Mutex::new(HashSet::new()));
    let roots_shared = Arc::new(roots.to_vec());
    let file_count = Arc::new(AtomicUsize::new(0));
    let dir_count = Arc::new(AtomicUsize::new(0));
    let mut workers = Vec::new();
    for _ in 0..jobs {
        let queue = Arc::clone(&queue);
        let lines = Arc::clone(&lines);
        let written = Arc::clone(&written);
        let dead = Arc::clone(&dead);
        let done_dirs = Arc::clone(&done_dirs);
        let done_files = Arc::clone(&done_files);
        let roots_shared = Arc::clone(&roots_shared);
        let file_count = Arc::clone(&file_count);
        let dir_count = Arc::clone(&dir_count);
        workers.push(std::thread::spawn(move || {
            loop {
                let next = {
                    let mut q = queue.lock().unwrap();
                    q.pop_front()
                };
                let (url, d) = match next {
                    Some(v) => v,
                    None => break,
                };
                if done_dirs.contains(&url) {
                    continue;
                }
                let html = match fetch_text(&url) {
                    Some(h) => h,
                    None => {
                        if dead.lock().unwrap().insert(url.clone()) {
                            eprintln!("index: listing returned void: {}", url);
                        }
                        continue;
                    }
                };
                let mut files = Vec::new();
                let mut sub = Vec::new();
                parse_listing(&url, &html, &mut files, &mut sub);
                sub.retain(|s| roots_shared.iter().any(|r| s.starts_with(r.as_str())));
                {
                    let mut w = written.lock().unwrap();
                    let mut l = lines.lock().unwrap();
                    for f in &files {
                        if w.insert(f.url.clone()) && !done_files.contains(&f.url) {
                            let stamp = match f.mtime {
                                Some(m) => m.to_string(),
                                None => "absent".to_string(),
                            };
                            l.push(format!(
                                "kernel {} {} {} {}\n",
                                f.url, f.family, f.size, stamp
                            ));
                            file_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    if w.insert(url.clone()) {
                        l.push(format!("dir {}\n", url));
                        dir_count.fetch_add(1, Ordering::Relaxed);
                    }
                }
                if depth == 0 || d + 1 < depth {
                    let mut q = queue.lock().unwrap();
                    for s in sub {
                        q.push_back((s, d + 1));
                    }
                }
                if delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
            }
        }));
    }
    for w in workers {
        let _ = w.join();
    }
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out_path);
    if let Ok(f) = out.as_mut() {
        let l = lines.lock().unwrap();
        for line in l.iter() {
            let _ = std::io::Write::write_all(f, line.as_bytes());
        }
    }
    let _ = out.as_mut().map(|f| f.flush());
    eprintln!(
        "index: {} files, {} dirs → {}",
        file_count.load(Ordering::Relaxed),
        dir_count.load(Ordering::Relaxed),
        out_path
    );
}

fn load_index(path: &str) -> Vec<IndexEntry> {
    let mut entries = Vec::new();
    if let Ok(content) = std::fs::read_to_string(path) {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("kernel ") {
                let mut parts = rest.split_whitespace();
                let url = match parts.next() {
                    Some(u) => u.to_string(),
                    None => continue,
                };
                let family = match parts.next() {
                    Some(f) => f.to_string(),
                    None => continue,
                };
                let size: u64 = match parts.next().and_then(|p| p.parse().ok()) {
                    Some(s) => s,
                    None => continue,
                };
                let mtime = match parts.next() {
                    Some("absent") => None,
                    Some(v) => match v.parse::<u64>() {
                        Ok(m) => Some(m),
                        Err(_) => continue,
                    },
                    None => None,
                };
                let name = url.rsplit('/').next().unwrap_or(&url).to_string();
                entries.push(IndexEntry {
                    url,
                    name,
                    family,
                    size,
                    mtime,
                });
            }
        }
    }
    entries
}

fn numeric_of(name: &str) -> Option<u64> {
    let digits: String = name
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

fn base_of(name: &str) -> String {
    let no_part = match name.find("_part-") {
        Some(i) => &name[..i],
        None => name,
    };
    match no_part.rsplit_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => no_part.to_string(),
    }
}

fn is_ssd(url: &str) -> bool {
    url.contains("ssd.jpl.nasa.gov")
}

fn is_light(name: &str) -> bool {
    name.contains('l') || name.ends_with('s')
}

fn pick_spk(candidates: &[IndexEntry]) -> Option<IndexEntry> {
    candidates
        .iter()
        .max_by(|a, b| {
            numeric_of(&a.name)
                .cmp(&numeric_of(&b.name))
                .then(is_ssd(&a.url).cmp(&is_ssd(&b.url)))
                .then(is_light(&a.name).cmp(&is_light(&b.name)))
                .then(b.name.len().cmp(&a.name.len()))
        })
        .cloned()
}

fn select_system(entries: &[IndexEntry], system: &str) -> Vec<IndexEntry> {
    let mut out = Vec::new();
    if system == "asteroids" {
        let mut asteroid_carrier = Vec::new();
        for e in entries
            .iter()
            .filter(|e| e.family == "spk" && e.name == "sb441-n16.bsp")
        {
            asteroid_carrier.push(e.clone());
        }
        if asteroid_carrier.is_empty() {
            eprintln!(
                "asteroids: sb441-n16.bsp absent from the index — the longbow has no carrier"
            );
            std::process::exit(1);
        }
        out.extend(asteroid_carrier);
        let mut sun_carrier = Vec::new();
        for e in entries
            .iter()
            .filter(|e| e.family == "spk-planets" && e.name == "de441.bsp")
        {
            sun_carrier.push(e.clone());
        }
        if sun_carrier.is_empty() {
            eprintln!(
                "asteroids: de441.bsp absent from the index — the sun's SSB state has no carrier"
            );
            std::process::exit(1);
        }
        out.extend(sun_carrier);
        out.sort_by(|a, b| numeric_of(&a.name).cmp(&numeric_of(&b.name)));
        return out;
    }
    if system == "planets" {
        let mut bases: BTreeMap<String, Vec<IndexEntry>> = BTreeMap::new();
        for e in entries.iter().filter(|e| e.family == "spk-planets") {
            bases
                .entry(base_of(&e.name))
                .or_insert_with(Vec::new)
                .push(e.clone());
        }
        match bases.get("de441") {
            Some(group) => match group.iter().find(|e| e.name == "de441.bsp") {
                Some(full) => out.push(full.clone()),
                None => out.extend(group.clone()),
            },
            None => {
                eprintln!(
                    "planets: de441 base absent from the index — the full de441.bsp has no carrier"
                );
                std::process::exit(1);
            }
        }
        for e in entries
            .iter()
            .filter(|e| e.family == "pck-text" && e.name.starts_with("pck0001"))
        {
            out.push(e.clone());
        }
        let bpc: Vec<IndexEntry> = entries
            .iter()
            .filter(|e| e.family == "bpc" && e.name.starts_with("moon_pa"))
            .cloned()
            .collect();
        if let Some(best) = pick_spk(&bpc) {
            out.push(best);
        }
        let fk_sel: Vec<IndexEntry> = entries
            .iter()
            .filter(|e| e.family == "fk" && e.name.starts_with("moon_de440"))
            .cloned()
            .collect();
        if let Some(best) = pick_spk(&fk_sel) {
            out.push(best);
        }
        out.sort_by(|a, b| numeric_of(&a.name).cmp(&numeric_of(&b.name)));
        return out;
    }
    if system == "juice" {
        for e in entries.iter().filter(|e| {
            e.family == "spk"
                && (e.name.starts_with("juice_crema")
                    || (e.name.starts_with("juice_cog") && e.name != "juice_cog_v00.bsp"))
        }) {
            out.push(e.clone());
        }
        for e in entries
            .iter()
            .filter(|e| e.family == "spk-satellites" && base_of(&e.name) == "jup365")
        {
            out.push(e.clone());
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        return out;
    }
    let prefix: String = system.chars().take(3).collect();
    if prefix.is_empty() {
        return out;
    }
    let spk: Vec<IndexEntry> = entries
        .iter()
        .filter(|e| e.family == "spk-satellites" && e.name.starts_with(prefix.as_str()))
        .cloned()
        .collect();
    if spk.is_empty() {
        return out;
    }
    let mut carrier_counts: Vec<(String, usize)> = Vec::new();
    for e in &spk {
        let base = base_of(&e.name);
        match carrier_counts.iter_mut().find(|(b, _)| *b == base) {
            Some((_, count)) => *count += 1,
            None => carrier_counts.push((base, 1)),
        }
    }
    let max_count = match carrier_counts.iter().map(|(_, count)| *count).max() {
        Some(count) => count,
        None => return out,
    };
    let moon_carriers: Vec<String> = carrier_counts
        .iter()
        .filter(|(_, count)| *count == max_count)
        .map(|(base, _)| base.clone())
        .collect();
    let mut ranked = spk.clone();
    ranked.sort_by(|a, b| {
        numeric_of(&b.name)
            .cmp(&numeric_of(&a.name))
            .then(is_ssd(&b.url).cmp(&is_ssd(&a.url)))
            .then(is_light(&b.name).cmp(&is_light(&a.name)))
            .then(a.name.len().cmp(&b.name.len()))
    });
    let mut bases: Vec<String> = Vec::new();
    for wanted in moon_carriers {
        if let Some(e) = spk.iter().find(|e| base_of(&e.name) == *wanted) {
            let base = base_of(&e.name);
            if !bases.contains(&base) {
                bases.push(base);
            }
        }
    }
    if bases.is_empty() {
        for e in &ranked {
            let base = base_of(&e.name);
            if !bases.contains(&base) {
                bases.push(base);
            }
            if bases.len() >= 2 {
                break;
            }
        }
    }
    let mut pushed: HashSet<String> = HashSet::new();
    for e in &spk {
        let base = base_of(&e.name);
        if bases.contains(&base) && pushed.insert(e.name.clone()) {
            out.push(e.clone());
        }
    }
    let pck: Vec<IndexEntry> = entries
        .iter()
        .filter(|e| e.family == "pck-text" && e.name.starts_with(&format!("pck.{}", prefix)))
        .cloned()
        .collect();
    if let Some(best) = pick_spk(&pck) {
        out.push(best);
    }
    out
}

fn summarize(index_path: &str, out_path: &str) {
    let entries = load_index(index_path);
    let mut family_files: BTreeMap<String, (usize, u64, Option<u64>)> = BTreeMap::new();
    for e in &entries {
        let slot = family_files.entry(e.family.clone()).or_insert((0, 0, None));
        slot.0 += 1;
        slot.1 += e.size;
        slot.2 = match (slot.2, e.mtime) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (None, Some(b)) => Some(b),
            _ => slot.2,
        };
    }
    let mut rows = String::new();
    let mut total_bytes = 0u64;
    for (family, (count, bytes, newest)) in &family_files {
        total_bytes += bytes;
        let newest = match newest {
            Some(m) => m.to_string(),
            None => "absent".to_string(),
        };
        rows.push_str(&format!(
            "| {} | {} | {} | {}\n",
            family, count, bytes, newest
        ));
    }
    let mut systems = String::new();
    let mut sys_list: Vec<String> = vec!["planets".to_string(), "asteroids".to_string()];
    for e in entries.iter().filter(|e| e.family == "spk-satellites") {
        let prefix: String = base_of(&e.name).chars().take(3).collect();
        if !prefix.is_empty() && !sys_list.contains(&prefix) {
            sys_list.push(prefix);
        }
    }
    sys_list.sort();
    for sys in &sys_list {
        let sel = select_system(&entries, sys);
        let mut spk_name = "—";
        let mut pck_name = "—";
        for e in &sel {
            match e.family.as_str() {
                "spk-planets" | "spk-satellites" | "spk" => spk_name = &e.name,
                "pck-text" => pck_name = &e.name,
                _ => {}
            }
        }
        systems.push_str(&format!("| {} | {} | {} |\n", sys, spk_name, pck_name));
    }
    let doc = format!(
        "# kernel-index — raw kernel inventory\n\n\
         Generated by `ephemeris_compiler --summarize` from the kernel index.\n\
         Canonical is the register `phi/measurements.φ`; this document is the reading copy.\n\n\
         ## Roots\n\
         - https://ssd.jpl.nasa.gov/ftp/ (JPL SSD — planet/satellite/small-body SPKs, PCKs, DASTCOM)\n\
         - https://naif.jpl.nasa.gov/pub/ (NAIF SPICE — generic_kernels + mission trees)\n\n\
         ## Family inventory ({} files, {} B)\n\
         | Family | Files | Bytes | Newest mtime (unix) |\n|---|---|---|---|\n{}\n\
         ## System resolution\n\
         | System | SPK | PCK |\n|---|---|---|\n{}\n",
        entries.len(),
        total_bytes,
        rows,
        systems
    );
    match std::fs::write(out_path, doc) {
        Ok(()) => eprintln!(
            "summarize: {} files, {} B → {}",
            entries.len(),
            total_bytes,
            out_path
        ),
        Err(e) => eprintln!("write {}: {}", out_path, e),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    omegaflow::archivar::cdn::require_ci();
    if args.len() < 2 {
        eprintln!(
            "usage: ephemeris_compiler --index --root <url> [--depth N] [--out <file>] [--delay-ms N] [--jobs N]"
        );
        eprintln!(
            "       ephemeris_compiler --summarize <index.φ> <docs/reference/kernel-index.md>"
        );
        eprintln!("       ephemeris_compiler --probe <jd> [--fk <file>]... [--bpc <file>]...");
        std::process::exit(1);
    }
    if args[1] == "--index" {
        let mut roots = Vec::new();
        let mut depth = 0usize;
        let mut out = "kernel-index.φ".to_string();
        let mut delay_ms = 300u64;
        let mut jobs = 1usize;
        let mut i = 2;
        while i < args.len() {
            match args[i].as_str() {
                "--root" => {
                    if let Some(r) = args.get(i + 1) {
                        roots.push(r.clone());
                    }
                    i += 1;
                }
                "--depth" => {
                    if let Some(d) = args.get(i + 1).and_then(|d| d.parse::<usize>().ok()) {
                        depth = d;
                    }
                    i += 1;
                }
                "--out" => {
                    if let Some(o) = args.get(i + 1) {
                        out = o.clone();
                    }
                    i += 1;
                }
                "--delay-ms" => {
                    delay_ms = args.get(i + 1).and_then(|d| d.parse().ok()).unwrap_or(300);
                    i += 1;
                }
                "--jobs" => {
                    if let Some(j) = args.get(i + 1).and_then(|d| d.parse::<usize>().ok()) {
                        jobs = if j == 0 { 1 } else { j };
                    }
                    i += 1;
                }
                _ => {}
            }
            i += 1;
        }
        if roots.is_empty() {
            eprintln!("--index: no roots given");
            std::process::exit(1);
        }
        crawl(&roots, depth, &out, delay_ms, jobs);
        return;
    }
    if args[1] == "--summarize" {
        let index_path = match args.get(2) {
            Some(p) => p,
            None => {
                eprintln!("--summarize: index path absent");
                std::process::exit(1);
            }
        };
        let out_path = match args.get(3) {
            Some(p) => p,
            None => {
                eprintln!("--summarize: output path absent");
                std::process::exit(1);
            }
        };
        summarize(index_path, out_path);
        return;
    }
    let mut probe_jd: Option<f64> = None;
    let mut fk_paths: Vec<String> = Vec::new();
    let mut bpc_paths: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--probe" => {
                probe_jd = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 1;
            }
            "--fk" => {
                if let Some(p) = args.get(i + 1) {
                    fk_paths.push(p.clone());
                }
                i += 1;
            }
            "--bpc" => {
                if let Some(p) = args.get(i + 1) {
                    bpc_paths.push(p.clone());
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let Some(jd) = probe_jd else {
        eprintln!(
            "ephemeris_compiler: raw reader modes are --index, --summarize and --probe"
        );
        std::process::exit(2);
    };
    let mut fk = FkFile::parse("");
    for fk_path in &fk_paths {
        match FkFile::open(fk_path) {
            Ok(f) => fk.insert_file(f),
            Err(e) => eprintln!("open {}: {}", fk_path, e),
        }
    }
    for f in &fk.frames {
        let rel = match f.tk.as_ref().and_then(|t| t.relative.clone()) {
            Some(s) => s,
            None => "absent".to_string(),
        };
        eprintln!(
            "fk frame {} {} class {:?} center {:?} tk={}",
            f.id, f.name, f.class, f.center, rel
        );
    }
    for bpc_path in &bpc_paths {
        let b = match BpcFile::open(bpc_path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("open {}: {}", bpc_path, e);
                continue;
            }
        };
        for frame in fk.frames.iter().filter(|f| f.class == Some(2)) {
            let et = (jd - J2000_EPOCH) * 86400.0;
            let Some((phi, theta, psi)) = b.orient(frame.id, 1, et) else {
                continue;
            };
            eprintln!(
                "probe {} ({}) jd {}: phi={:.9} rad theta={:.9} rad psi={:.9} rad",
                frame.name, frame.id, jd, phi, theta, psi
            );
            let Some(child) = fk.tkframe_child_of(&frame.name) else {
                continue;
            };
            let Some((rot, via)) = fk.tkframe_rotation(child.id) else {
                continue;
            };
            let m_me = matmul(&rot, &libration_matrix(phi, theta, psi));
            let (ra2, dec2, w2) = iau_angles_from_matrix(m_me);
            eprintln!(
                "probe {} ({}) via {}: me=({:.6}, {:.6}, {:.6})",
                child.name, child.id, via, ra2, dec2, w2
            );
            let et2 = (jd + 10.0 - J2000_EPOCH) * 86400.0;
            if let Some((phi2, theta2, psi2)) = b.orient(frame.id, 1, et2) {
                let m_me2 = matmul(&rot, &libration_matrix(phi2, theta2, psi2));
                let (_, _, w3) = iau_angles_from_matrix(m_me2);
                let mut drift = w3 - w2;
                while drift > 180.0 {
                    drift -= 360.0;
                }
                while drift < -180.0 {
                    drift += 360.0;
                }
                eprintln!("probe: me-W drift over 10 d = {:.6} deg/d", drift / 10.0);
            }
        }
    }
}

