use omegaflow::archivar::geo::{COMP_IGETS_G, GeoRec, MAGIC_IGETS, parse_bin, write_bin};
use omegaflow::cdn::keep_local;
use omegaflow::lsk::{LeapSeconds, days_from_civil, parse as parse_lsk};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const NETLOC: &str = "dataservices.gfz-potsdam.de";
const SFTP_HOST: &str = "sftp://igetsftp.gfz.de";
const FILL: f64 = 999999.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_secret(text: &str, key: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key && !v.trim().is_empty() {
                found = Some(v.trim().to_string());
            }
        }
    }
    found
}

fn secret(name: &str) -> Option<String> {
    if let Ok(v) = std::env::var(name) {
        if !v.is_empty() {
            return Some(v);
        }
    }
    let body = std::fs::read_to_string(".secrets.local").ok()?;
    parse_secret(&body, name)
}

fn login_name() -> Option<String> {
    let user = secret("IGETS_USER")?;
    Some(user.replace('@', "_at_"))
}

struct Sftp {
    login: String,
    password: String,
}

impl Sftp {
    fn list(&self, rel: &str) -> Option<Vec<(String, bool, Option<u64>)>> {
        let url = if rel.is_empty() {
            format!("{SFTP_HOST}/")
        } else {
            format!("{SFTP_HOST}/{rel}/")
        };
        let out = Command::new("curl")
            .arg("-sS")
            .arg("--insecure")
            .arg("--max-time")
            .arg("120")
            .arg("-u")
            .arg(format!("{}:{}", self.login, self.password))
            .arg(&url)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut entries = Vec::new();
        for line in text.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 9 {
                continue;
            }
            let kind = fields[0].as_bytes().first().copied()?;
            let name = fields[8..].join(" ");
            if name == "." || name == ".." {
                continue;
            }
            let size: Option<u64> = fields[4].parse().ok();
            if kind == b'd' {
                entries.push((name, true, size));
            } else if kind == b'-' {
                entries.push((name, false, size));
            }
        }
        Some(entries)
    }

    fn fetch(&self, rel: &str) -> Option<Vec<u8>> {
        let url = format!("{SFTP_HOST}/{rel}");
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            let out = Command::new("curl")
                .arg("-sS")
                .arg("--insecure")
                .arg("--max-time")
                .arg("300")
                .arg("-u")
                .arg(format!("{}:{}", self.login, self.password))
                .arg(&url)
                .output()
                .ok();
            if let Some(out) = out {
                if out.status.success() {
                    return Some(out.stdout);
                }
                eprintln!(
                    "fetch {rel}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
        }
        None
    }
}

struct Ggp {
    lat: f64,
    lon: f64,
    alt: f64,
    scale: f64,
    samples: Vec<(f64, f64)>,
}

#[derive(Clone, Copy)]
enum GravCol {
    Fil,
    NmPerS2,
    Volts,
    Millivolts,
}

fn norm_key(k: &str) -> String {
    let mut out = String::with_capacity(k.len());
    let mut gap = false;
    for c in k.chars() {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            out.push(c.to_ascii_lowercase());
            gap = false;
        } else {
            gap = true;
        }
    }
    out
}

fn gravity_col(token: &str) -> Option<(GravCol, f64)> {
    if token == "g_fil" {
        return Some((GravCol::Fil, 1.0));
    }
    if token == "gravity" {
        return Some((GravCol::NmPerS2, 1.0));
    }
    let unit = token.strip_prefix("gravity(")?.strip_suffix(')')?;
    let lower = unit.to_ascii_lowercase();
    match lower.as_str() {
        "nm/s**2" | "nm/s2" | "nm/s^2" | "nm.s-2" => Some((GravCol::NmPerS2, 1.0)),
        "v" => Some((GravCol::Volts, 1.0)),
        "mv" => Some((GravCol::Millivolts, 1.0)),
        _ => {
            let stem = lower.strip_suffix("gal")?;
            let prefix = stem
                .trim()
                .trim_end_matches(|c: char| c == 'µ' || c == 'μ' || c == 'u');
            let mult: f64 = if prefix.is_empty() {
                1.0
            } else {
                prefix.parse().ok()?
            };
            if mult.is_finite() && mult > 0.0 {
                Some((GravCol::NmPerS2, mult * 10.0))
            } else {
                None
            }
        }
    }
}

fn first_num(v: &str) -> Option<f64> {
    v.split_whitespace().next()?.parse().ok()
}

fn parse_ggp(text: &str) -> Result<Ggp, &'static str> {
    let mut lat = None;
    let mut lon = None;
    let mut alt = None;
    let mut gcal_v = None;
    let mut gcal_mv = None;
    let mut grav_col: Option<(usize, GravCol, f64)> = None;
    let mut samples: Vec<(f64, f64)> = Vec::new();
    for line in text.lines() {
        if grav_col.is_none() {
            if let Some((k, v)) = line.split_once(':') {
                let nk = norm_key(k);
                if nk.starts_with("n latitude") && lat.is_none() {
                    lat = first_num(v);
                } else if nk.starts_with("e longitude") && lon.is_none() {
                    lon = first_num(v);
                } else if (nk.starts_with("height")
                    || nk.starts_with("elevation")
                    || nk.starts_with("geoid"))
                    && alt.is_none()
                {
                    alt = first_num(v);
                } else if nk.contains("grav") && nk.contains("cal") {
                    let unit_mult = if nk.contains("gal") {
                        10.0
                    } else if nk.contains("nm") {
                        1.0
                    } else {
                        0.0
                    };
                    if unit_mult > 0.0 {
                        if let Some(val) = first_num(v) {
                            if val.is_finite() {
                                let scaled = val * unit_mult;
                                if nk.contains("mv") {
                                    gcal_mv = Some(scaled);
                                } else {
                                    gcal_v = Some(scaled);
                                }
                            }
                        }
                    }
                }
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.first() == Some(&"yyyymmdd") {
                let mut found = None;
                for (i, p) in parts.iter().enumerate() {
                    if let Some((col, mult)) = gravity_col(p) {
                        found = Some((i, col, mult));
                    }
                }
                grav_col = found;
            }
            continue;
        }
        let col = grav_col.unwrap().0;
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() <= col
            || parts[0].len() != 8
            || !parts[0].bytes().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        let y: i64 = match parts[0][0..4].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let mo: i64 = match parts[0][4..6].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let d: i64 = match parts[0][6..8].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let clock: i64 = match parts[1].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let hh = clock / 10000;
        let mm = (clock / 100) % 100;
        let ss = clock % 100;
        if hh > 23 || mm > 59 || ss > 60 {
            continue;
        }
        let raw: f64 = match parts[col].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        if !raw.is_finite() || raw.abs() >= FILL {
            continue;
        }
        let Some(days) = days_from_civil(y, mo, d) else {
            continue;
        };
        let unix = days as f64 * 86400.0 + hh as f64 * 3600.0 + mm as f64 * 60.0 + ss as f64;
        samples.push((unix, raw));
    }
    let (lat, lon, alt) = match (lat, lon, alt) {
        (Some(la), Some(lo), Some(al)) => (la, lo, al),
        _ => return Err("station coordinates absent"),
    };
    if !(lat.is_finite() && lon.is_finite() && alt.is_finite()) {
        return Err("station coordinates non-finite");
    }
    if samples.is_empty() {
        return Err("no sample rows carry a measured gravity value");
    }
    let (_, col, col_mult) = grav_col.ok_or("gravity column absent")?;
    let scale = col_mult
        * match col {
            GravCol::Fil | GravCol::NmPerS2 => 1.0,
            GravCol::Volts => {
                let g = gcal_v.ok_or("calibration absent for gravity(V)")?;
                if !g.is_finite() {
                    return Err("calibration non-finite for gravity(V)");
                }
                g
            }
            GravCol::Millivolts => {
                let g = gcal_mv.ok_or("calibration absent for gravity(mV)")?;
                if !g.is_finite() {
                    return Err("calibration non-finite for gravity(mV)");
                }
                g
            }
        };
    Ok(Ggp {
        lat,
        lon,
        alt,
        scale,
        samples,
    })
}

fn median_interval(samples: &[(f64, f64)]) -> f64 {
    let mut ts: Vec<f64> = samples.iter().map(|s| s.0).collect();
    ts.sort_by(f64::total_cmp);
    let mut diffs: Vec<f64> = ts
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0.0)
        .collect();
    if diffs.is_empty() {
        return 0.0;
    }
    diffs.sort_by(f64::total_cmp);
    diffs[diffs.len() / 2]
}

fn compile_file(
    text: &str,
    lsk: &LeapSeconds,
    bucket_s: f64,
    records: &mut Vec<GeoRec>,
) -> Result<usize, &'static str> {
    let ggp = parse_ggp(text)?;
    let raw_width = median_interval(&ggp.samples);
    let mut series: Vec<(f64, f64)> = Vec::new();
    if bucket_s > 0.0 {
        let mut sums: HashMap<i64, (f64, usize)> = HashMap::new();
        for (unix, raw) in &ggp.samples {
            let key = (*unix / bucket_s).floor() as i64;
            let slot = sums.entry(key).or_insert((0.0, 0));
            slot.0 += raw;
            slot.1 += 1;
        }
        let mut keys: Vec<i64> = sums.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let (sum, n) = sums[&key];
            series.push((key as f64 * bucket_s, sum / n as f64));
        }
    } else {
        series = ggp.samples.clone();
    }
    let width = if bucket_s > 0.0 { bucket_s } else { raw_width };
    let mut n = 0usize;
    for (unix, raw) in &series {
        let Some(t) = lsk.unix_to_tdb(*unix) else {
            continue;
        };
        records.push(GeoRec {
            t,
            lat: ggp.lat,
            lon: ggp.lon,
            alt: ggp.alt,
            freq: 0.0,
            bin_width: width,
            val: raw * ggp.scale,
            comp: COMP_IGETS_G,
            station: 0,
        });
        n += 1;
    }
    Ok(n)
}

fn walk_local(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_local(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("ggp") {
            out.push(path);
        }
    }
}

fn path_allowed(rel: &str, station: &Option<String>, level: &Option<String>) -> bool {
    let comps: Vec<&str> = rel.split('/').collect();
    if let Some(st) = station {
        if comps.first() != Some(&st.as_str()) {
            return false;
        }
    }
    if let Some(lv) = level {
        let want = format!("Level{lv}");
        let has_level = comps.iter().any(|c| c.starts_with("Level"));
        if has_level && !comps.iter().any(|c| c.eq_ignore_ascii_case(&want)) {
            return false;
        }
    }
    true
}

fn walk_sftp(
    sftp: &Sftp,
    rel: &str,
    station: &Option<String>,
    level: &Option<String>,
    emit: &mut dyn FnMut(&str, Option<u64>),
    limit: Option<usize>,
    emitted: &mut usize,
) {
    if let Some(cap) = limit {
        if *emitted >= cap {
            return;
        }
    }
    let Some(entries) = sftp.list(rel) else {
        eprintln!("list {rel}: void — the branch stays unharvested");
        return;
    };
    for (name, is_dir, size) in entries {
        let child = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if is_dir {
            if path_allowed(&child, station, level) {
                walk_sftp(sftp, &child, station, level, emit, limit, emitted);
            }
        } else if name.ends_with(".ggp") && path_allowed(&child, station, level) {
            emit(&child, size);
            *emitted += 1;
            if let Some(cap) = limit {
                if *emitted >= cap {
                    return;
                }
            }
        }
    }
}

fn download(sftp: &Sftp, remote: &[(String, Option<u64>)], cache: &Path, files: &mut Vec<PathBuf>) {
    for (rel, size) in remote {
        let local = cache.join(rel);
        if local.exists() {
            if let (Some(want), Ok(meta)) = (size, std::fs::metadata(&local)) {
                if meta.len() == *want {
                    files.push(local);
                    continue;
                }
                let _ = std::fs::remove_file(&local);
            }
        }
        let Some(bytes) = sftp.fetch(rel) else {
            continue;
        };
        if let Some(want) = size {
            if bytes.len() as u64 != *want {
                eprintln!(
                    "{rel}: {} B fetched, {want} B listed — file skipped",
                    bytes.len()
                );
                continue;
            }
        }
        if let Some(parent) = local.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = local.with_extension("part");
        if std::fs::write(&tmp, &bytes).is_err() {
            continue;
        }
        if std::fs::rename(&tmp, &local).is_err() {
            let _ = std::fs::remove_file(&tmp);
            continue;
        }
        files.push(local);
    }
}

enum Source {
    Local(PathBuf),
    Remote(String),
}

impl Source {
    fn label(&self) -> String {
        match self {
            Source::Local(p) => p.display().to_string(),
            Source::Remote(r) => r.clone(),
        }
    }
}

fn decode(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().into_iter().map(|b| b as char).collect(),
    }
}

fn source_text(src: &Source, sftp: &Option<Sftp>) -> Option<String> {
    match src {
        Source::Local(p) => std::fs::read(p).ok().map(decode),
        Source::Remote(r) => {
            let bytes = sftp.as_ref()?.fetch(r)?;
            Some(decode(bytes))
        }
    }
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let probe = args.iter().any(|a| a == "--probe");
    let list_only = args.iter().any(|a| a == "--list");
    let list_stations = args.iter().any(|a| a == "--list-stations");
    let station = arg_value(&args, "--station");
    let level = arg_value(&args, "--level");
    let limit: Option<usize> = arg_value(&args, "--limit-files").and_then(|v| v.parse().ok());

    let stream = args.iter().any(|a| a == "--stream");
    let sources: Vec<Source>;
    let mut sftp_holder: Option<Sftp> = None;
    if let Some(dir) = arg_value(&args, "--in") {
        let mut files: Vec<PathBuf> = Vec::new();
        walk_local(Path::new(&dir), &mut files);
        files.sort();
        sources = files.into_iter().map(Source::Local).collect();
    } else {
        let Some(login) = login_name() else {
            eprintln!("IGETS_USER absent — no login name (SFTP stays unread)");
            std::process::exit(1);
        };
        let Some(password) = secret("IGETS_PASS") else {
            eprintln!("IGETS_PASS absent — no credential (SFTP stays unread)");
            std::process::exit(1);
        };
        let cache = match arg_value(&args, "--cache") {
            Some(v) => v,
            None => "data/igetsftp.gfz.de".to_string(),
        };
        let sftp = Sftp { login, password };
        if list_stations {
            let Some(root) = sftp.list("") else {
                eprintln!("root listing void — no station flows");
                std::process::exit(1);
            };
            let mut names: Vec<String> = Vec::new();
            for (name, is_dir, _) in root {
                if !is_dir {
                    continue;
                }
                let Some(entries) = sftp.list(&name) else {
                    eprintln!("{name}: listing void — station skipped");
                    continue;
                };
                let mut carries = entries
                    .iter()
                    .any(|(n, d, _)| *d && n.eq_ignore_ascii_case("Level2"));
                if !carries {
                    for (code, code_dir, _) in &entries {
                        if !*code_dir {
                            continue;
                        }
                        let Some(sub) = sftp.list(&format!("{name}/{code}")) else {
                            continue;
                        };
                        if sub
                            .iter()
                            .any(|(n, d, _)| *d && n.eq_ignore_ascii_case("Level2"))
                        {
                            carries = true;
                            break;
                        }
                    }
                }
                if carries {
                    println!("{name}");
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                    names.push(name);
                }
            }
            eprintln!("{} stations carry Level2: {}", names.len(), names.join(" "));
            return;
        }
        if list_only {
            let mut count = 0usize;
            let mut total = 0u64;
            walk_sftp(
                &sftp,
                "",
                &station,
                &level,
                &mut |rel, size| {
                    count += 1;
                    if let Some(s) = size {
                        total += s;
                    }
                    match size {
                        Some(s) => println!("{s}\t{rel}"),
                        None => println!("?\t{rel}"),
                    }
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                },
                limit,
                &mut 0usize,
            );
            eprintln!("{count} .ggp files, {total} B on the SFTP tree");
            return;
        }
        let mut remote = Vec::new();
        walk_sftp(
            &sftp,
            "",
            &station,
            &level,
            &mut |rel, size| remote.push((rel.to_string(), size)),
            limit,
            &mut 0usize,
        );
        if stream {
            sources = remote.into_iter().map(|(r, _)| Source::Remote(r)).collect();
        } else {
            let mut files: Vec<PathBuf> = Vec::new();
            download(&sftp, &remote, Path::new(&cache), &mut files);
            files.sort();
            sources = files.into_iter().map(Source::Local).collect();
        }
        sftp_holder = Some(sftp);
    }

    if sources.is_empty() {
        eprintln!("igets: no .ggp files flow — the bin stays unwritten (0 honored)");
        std::process::exit(1);
    }

    if probe {
        for src in &sources {
            let Some(text) = source_text(src, &sftp_holder) else {
                continue;
            };
            println!("=== {} ===", src.label());
            for l in text.lines().take(10) {
                println!("{l}");
            }
        }
        eprintln!("{} .ggp files flow from the tree", sources.len());
        return;
    }

    let out_bin = match arg_value(&args, "--out-bin") {
        Some(v) => v,
        None => {
            eprintln!("--out-bin <path> required");
            std::process::exit(1);
        }
    };
    let lsk_text = match arg_value(&args, "--lsk")
        .and_then(|p| omegaflow::archivar::fetch::read_text_url_or_file(&p))
    {
        Some(t) => t,
        None => {
            eprintln!("--lsk absent — the TDB conversion stays void (no fabricated epoch)");
            std::process::exit(1);
        }
    };
    let lsk = match parse_lsk(&lsk_text) {
        Some(l) => l,
        None => {
            eprintln!("--lsk parses void — the leap-second table stays unread");
            std::process::exit(1);
        }
    };
    let bucket_min: Option<f64> = arg_value(&args, "--bucket-min").and_then(|v| v.parse().ok());
    if let Some(m) = bucket_min {
        if !m.is_finite() || m < 0.0 {
            eprintln!("--bucket-min {m} carries no measured bucket width");
            std::process::exit(1);
        }
    }
    let bucket_s = bucket_min.map_or(f64::NEG_INFINITY, |m| m * 60.0);

    let mut records: Vec<GeoRec> = Vec::new();
    let mut parsed = 0usize;
    for src in &sources {
        let Some(text) = source_text(src, &sftp_holder) else {
            eprintln!("{}: unreadable — file skipped", src.label());
            continue;
        };
        let n = compile_file(&text, &lsk, bucket_s, &mut records);
        match n {
            Ok(0) => eprintln!(
                "{}: no measured samples convert — file skipped",
                src.label()
            ),
            Ok(_) => parsed += 1,
            Err(reason) => eprintln!("{}: {} — file skipped", src.label(), reason),
        }
    }

    if records.is_empty() {
        eprintln!("{out_bin}: 0 geo records — the empty shard flows (absent, 0 honored)");
    }
    records.sort_by(|a, b| a.t.total_cmp(&b.t));

    let bytes = write_bin(MAGIC_IGETS, &records);
    if std::fs::write(&out_bin, &bytes).is_err() {
        eprintln!("write {out_bin} returned void");
        std::process::exit(1);
    }
    match parse_bin(MAGIC_IGETS, &bytes) {
        Some(parsed_bin) => eprintln!(
            "{}: {} geo records ({parsed} files, {}, {} B), roundtrip parses",
            out_bin,
            parsed_bin.len(),
            match bucket_min {
                Some(m) => format!("{m}-min mean buckets"),
                None => "raw samples".to_string(),
            },
            bytes.len()
        ),
        None => {
            eprintln!("{out_bin}: roundtrip parse void — the bin stays unverified");
            std::process::exit(1);
        }
    }
    if ci_mode && !keep_local(NETLOC, &out_bin) {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_level1_volts_with_calibration() {
        let text = "N Latitude (deg)        :    49.1458\n\
                    E Longitude (deg)       :    12.8794\n\
                    Height (m)              :   612.0000\n\
                    Gravity Cal (nm.s-2/V)  :  -981.0000\n\
                    yyyymmdd hhmmss gravity(V) pressure(V)\n\
                    19960728   3100  -3.20846  -1.23986\n";
        let ggp = parse_ggp(text).expect("level1 parses");
        assert_eq!(ggp.samples.len(), 1);
        assert!((ggp.scale - -981.0).abs() < 1e-9);
        let val = ggp.samples[0].1 * ggp.scale;
        assert!((val - 3147.49926).abs() < 1e-3);
    }

    #[test]
    fn parses_level2_g_fil_without_calibration() {
        let text = "N Latitude (deg)     :  50.6093      0.0005 measured\n\
                    E Longitude (deg)    :   6.0066      0.0005 measured\n\
                    Geoid Height (m)     : 250.0000      0.1000 measured\n\
                    Calibration          :   784.220 &    60.000 from 20110616 to 20210331\n\
                    yyyymmdd hhmmss     g_fil     p_fil   g_nofil   p_nofil\n\
                    20210201      0 -1788.305   983.872 99999.999 99999.999\n";
        let ggp = parse_ggp(text).expect("level2 parses");
        assert_eq!(ggp.scale, 1.0);
        assert_eq!(ggp.samples.len(), 1);
        assert!((ggp.samples[0].1 - -1788.305).abs() < 1e-9);
    }

    #[test]
    fn parses_gravity_nm_s2_column() {
        let text = "N Latitude (deg)     :  50.6093    0.0005 measured\n\
                    E Longitude (deg)    :   6.0066    0.0005 measured\n\
                    Geoid Height (m)     : 250.0       0.1    measured\n\
                    Gravity Cal (uGal/V) : -784.2200   0.7    measured\n\
                    yyyymmdd hhmmss gravity(nm/s**2) pressure(hpa)\n\
                    20110101 000000 -5121.711  1008.248\n";
        let ggp = parse_ggp(text).expect("nm/s2 column parses");
        assert_eq!(ggp.scale, 1.0);
        assert!((ggp.samples[0].1 - -5121.711).abs() < 1e-9);
    }

    #[test]
    fn rejects_uncalibrated_volts() {
        let text = "N Latitude (deg)     :  50.608520    0.0005 measured\n\
                    E Longitude (deg)    :   6.009539    0.0005 measured\n\
                    Elevation MSL (m)    : 250.0         0.1    measured\n\
                    yyyymmdd hhmmss gravity(V) pressure(V)\n\
                    20210101 000000 -6.335938  2.930177\n";
        assert!(parse_ggp(text).is_err());
    }

    #[test]
    fn parses_double_space_latitude() {
        let text = "N Latitude  (deg)     :  39.1333    0.00010\n\
                    E Longitude (deg)    :  141.1334   0.00010\n\
                    Height (m)           :  105.0000   1.00000\n\
                    yyyymmdd hhmmss g_fil p_fil\n\
                    20160501 000100 -1788.305 983.872\n";
        let ggp = parse_ggp(text).expect("double-space latitude parses");
        assert_eq!(ggp.scale, 1.0);
        assert_eq!(ggp.samples.len(), 1);
    }

    #[test]
    fn parses_millivolts_with_calibration() {
        let text = "N Latitude  (deg)      :  39.1333    0.00010\n\
                    E Longitude (deg)      :  141.1334   0.00010\n\
                    Height (m)             :  105.0000   1.00000\n\
                    Grav.Cal (nm.S-2/mV)   :  -0.5608    0.00029\n\
                    yyyymmdd hhmmss gravity(mV) pressure(hpa)\n\
                    20160501 000100  3820.214  1005.886\n";
        let ggp = parse_ggp(text).expect("mV column parses");
        assert_eq!(ggp.samples.len(), 1);
        assert!((ggp.scale - -0.5608).abs() < 1e-9);
        let val = ggp.samples[0].1 * ggp.scale;
        assert!((val - (3820.214 * -0.5608)).abs() < 1e-6);
    }

    #[test]
    fn rejects_uncalibrated_millivolts() {
        let text = "N Latitude (deg)    :  39.1333\n\
                    E Longitude (deg)   :  141.1334\n\
                    Height (m)          :  105.0000\n\
                    yyyymmdd hhmmss gravity(mV) pressure(hpa)\n\
                    20160501 000100  3820.214  1005.886\n";
        assert!(parse_ggp(text).is_err());
    }

    #[test]
    fn rejects_unknown_gravity_column() {
        let text = "N Latitude (deg)    :  39.1333\n\
                    E Longitude (deg)   :  141.1334\n\
                    Height (m)          :  105.0000\n\
                    yyyymmdd hhmmss gravity(mGal) pressure(hpa)\n\
                    20160501 000100  3820.214  1005.886\n";
        assert!(parse_ggp(text).is_err());
    }

    #[test]
    fn parses_ugal_per_volt_calibration() {
        let text = "N Latitude (deg)     :  -6.8964\n\
                    E Longitude (deg)    : 107.6317\n\
                    Height (m)           :   713.00\n\
                    Gravity Cal (ugal/V) : -52.1500\n\
                    yyyymmdd hhmmss gravity(V) pressure(hPa)\n\
                    19980301 000100  0.3000  1005.0\n";
        let ggp = parse_ggp(text).expect("ugal/V calibration parses");
        assert!((ggp.scale - (-521.5)).abs() < 1e-9);
    }

    #[test]
    fn parses_period_coordinates() {
        let text = "N. Latitude (deg)    :  48.32940   0.00001 measured\n\
                    E. Longitude (deg)   :   8.32841   0.00002 measured\n\
                    Elevation MSL (m)    :   589.400     0.010 measured\n\
                    Calibration          :  -800.060 &     1.000 from 20091001 to 20190131\n\
                    yyyymmdd hhmmss g_fil p_fil\n\
                    20170601 000100 -1788.305 983.872\n";
        let ggp = parse_ggp(text).expect("period coordinates parse");
        assert_eq!(ggp.samples.len(), 1);
    }

    #[test]
    fn parses_compact_coordinates_and_0_1_ugal_column() {
        let text = "N.Latitude(deg)       :   30.5159\n\
                    E.Longitude(deg)      :  114.4898\n\
                    Height(m)             :   80.00\n\
                    Gravity Cal(ugal/V)   :  -84.6550\n\
                    yyyymmdd hhmmss gravity(0.1ugal) pressure(mbar)\n\
                    20051101 000000  461.268  1003.458\n";
        let ggp = parse_ggp(text).expect("compact coordinates and 0.1ugal column parse");
        assert!((ggp.scale - 1.0).abs() < 1e-9);
        assert!((ggp.samples[0].1 - 461.268).abs() < 1e-9);
    }

    #[test]
    fn parses_bare_gravity_column() {
        let text = "N Latitude             :   44.1235\n\
                    E Longitude            :   11.1183\n\
                    Height m               :  890.00000\n\
                    Gravity cal (nm.s-2/V) : -649.000\n\
                    yyyymmdd hhmmss  gravity   pressure\n\
                    19990430 000100  5422.170   914.809\n";
        let ggp = parse_ggp(text).expect("bare gravity column parses");
        assert!((ggp.scale - 1.0).abs() < 1e-9);
        assert!((ggp.samples[0].1 - 5422.170).abs() < 1e-9);
    }

    #[test]
    fn parses_lowercase_mv_column() {
        let text = "N. Latitude (deg)    :  26.8956\n\
                    E. Longitude (deg)   : 100.2323\n\
                    Elevation MSL(m)     : 2435.00\n\
                    Grav.Cal (nm.S-2/mV) : -0.7467\n\
                    yyyymmdd hhmmss gravity(mv) pressure(hpa)\n\
                    20170501 000100  3820.214  1005.886\n";
        let ggp = parse_ggp(text).expect("lowercase mv column parses");
        assert!((ggp.scale - -0.7467).abs() < 1e-9);
    }

    #[test]
    fn parses_latin1_header_bytes() {
        let raw = b"N Latitude (deg)    :  39.1333\n\
                    E Longitude (deg)   : 141.1334\n\
                    Height (m)          : 105.0000\n\
                    Station             : K\xf6nig\n\
                    yyyymmdd hhmmss g_fil p_fil\n\
                    20160501 000100 -1788.305 983.872\n";
        let ggp = parse_ggp(&decode(raw.to_vec())).expect("latin1 header parses");
        assert_eq!(ggp.samples.len(), 1);
    }
}
