use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::json::{JsonVal, jnum, jstr, parse_json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const UA: &str = "omegaflow-exoplanet-survey/0.1";
const PC_CM: f64 = 3.0857e18;
const NASA_TAP: &str = "https://exoplanetarchive.ipac.caltech.edu/TAP/sync";
const VIZIER_BASE: &str = "https://vizier.cfa.harvard.edu/viz-bin/asu-tsv";
const POLANSKI_URL: &str = "https://aspolanski.github.io/stellar_labels_polanski.csv";

const PSCOMPPARS_COLS: &str =
    "hostname,pl_name,st_teff,st_rad,pl_orbsmax,st_met,st_rotp,st_vsin,ra,dec,sy_dist";
const SPECTRA_ADQL: &str = "SELECT p.hostname, s.pl_name, s.bibcode, s.instrument, s.minwavelng, s.maxwavelng FROM spectra s, ps p WHERE s.pl_name = p.pl_name AND p.default_flag = 1 AND p.ra IS NOT NULL AND p.dec IS NOT NULL AND s.facility LIKE '%James Webb Space Telescope%' AND s.spec_type = 'Transmission' AND (s.instrument LIKE '%NIRSpec%' OR s.instrument LIKE '%NIRISS%' OR s.instrument LIKE '%MIRI%')";

struct IndexRow {
    asset: String,
    url: String,
    doi_or_bibcode: String,
    sha256: String,
    bytes: usize,
    retrieved_unix: u64,
    note: String,
}

fn unix_now() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs(),
        Err(_) => {
            eprintln!(
                "exoplanet_survey_compiler: system clock before UNIX_EPOCH — timestamp pending (nicht_gemessen)"
            );
            std::process::exit(1);
        }
    }
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn fetch_url(url: &str) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("-L")
        .arg("--retry")
        .arg("2")
        .arg("--retry-delay")
        .arg("2")
        .arg("-m")
        .arg("120")
        .arg("-A")
        .arg(UA)
        .arg("-w")
        .arg("\n%{http_code}")
        .arg(url);
    let out = cmd.output().map_err(|e| format!("curl {url}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "curl {url}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let stdout = out.stdout;
    let idx = stdout
        .iter()
        .rposition(|&b| b == b'\n')
        .ok_or_else(|| format!("{url}: empty reply"))?;
    let code = String::from_utf8_lossy(&stdout[idx + 1..])
        .trim()
        .to_string();
    if code != "200" {
        return Err(format!("{url}: HTTP {code}"));
    }
    Ok(stdout[..idx].to_vec())
}

fn write_at(root: &Path, rel: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(path)
}

fn record(
    index: &mut Vec<IndexRow>,
    raw_dir: &Path,
    asset: &str,
    url: &str,
    doi_or_bibcode: &str,
    bytes: &[u8],
    note: &str,
) -> Result<(), String> {
    write_at(raw_dir, asset, bytes)?;
    index.push(IndexRow {
        asset: format!("raw/{asset}"),
        url: url.to_string(),
        doi_or_bibcode: doi_or_bibcode.to_string(),
        sha256: sha256_hex(bytes),
        bytes: bytes.len(),
        retrieved_unix: unix_now(),
        note: note.to_string(),
    });
    Ok(())
}

fn fetch_record(
    index: &mut Vec<IndexRow>,
    raw_dir: &Path,
    asset: &str,
    url: &str,
    doi_or_bibcode: &str,
    note: &str,
) -> Result<Vec<u8>, String> {
    let bytes = fetch_url(url).map_err(|e| format!("{asset}: {e}"))?;
    record(index, raw_dir, asset, url, doi_or_bibcode, &bytes, note)?;
    Ok(bytes)
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn fmt_opt(v: Option<f64>) -> Option<String> {
    v.filter(|x| x.is_finite()).map(|x| x.to_string())
}

fn push_opt(fields: &mut Vec<String>, key: &str, v: Option<f64>) {
    if let Some(text) = fmt_opt(v) {
        fields.push(format!("\"{}\":{}", json_escape(key), text));
    }
}

fn push_str_opt(fields: &mut Vec<String>, key: &str, v: Option<&str>) {
    if let Some(s) = v.filter(|s| !s.is_empty()) {
        fields.push(format!("\"{}\":\"{}\"", json_escape(key), json_escape(s)));
    }
}

#[derive(Clone)]
struct HostCoord {
    ra: Option<f64>,
    dec: Option<f64>,
    sy_dist: Option<f64>,
}

fn parse_planet_json(body: &str) -> Result<BTreeMap<String, HostCoord>, String> {
    let root = parse_json(body).ok_or_else(|| "pscomppars: json absent".to_string())?;
    let rows: &[JsonVal] = match &root {
        JsonVal::Arr(a) => a,
        _ => return Err("pscomppars: root is not an array".to_string()),
    };
    let mut hosts: BTreeMap<String, HostCoord> = BTreeMap::new();
    for row in rows {
        let Some(host) = jstr(row, "hostname") else {
            continue;
        };
        if host.is_empty() {
            continue;
        }
        let entry = hosts.entry(host).or_insert(HostCoord {
            ra: None,
            dec: None,
            sy_dist: None,
        });
        if let (Some(ra), Some(dec)) = (
            jnum(row, "ra").filter(|v| v.is_finite()),
            jnum(row, "dec").filter(|v| v.is_finite()),
        ) && entry.ra.is_none()
        {
            entry.ra = Some(ra);
            entry.dec = Some(dec);
        }
        if let Some(d) = jnum(row, "sy_dist").filter(|v| v.is_finite() && *v > 0.0)
            && entry.sy_dist.is_none()
        {
            entry.sy_dist = Some(d);
        }
    }
    Ok(hosts)
}

struct SpectrumRow {
    host: String,
}

fn parse_spectra_json(body: &str) -> Result<Vec<SpectrumRow>, String> {
    let root = parse_json(body).ok_or_else(|| "jwst spectra: json absent".to_string())?;
    let rows: &[JsonVal] = match &root {
        JsonVal::Arr(a) => a,
        JsonVal::Obj(o) => match o.get("data") {
            Some(JsonVal::Arr(a)) => a,
            _ => return Err("jwst spectra: data array absent".to_string()),
        },
        _ => return Err("jwst spectra: root is not an array".to_string()),
    };
    let mut out = Vec::new();
    for row in rows {
        let (Some(host), Some(pl_name)) = (jstr(row, "hostname"), jstr(row, "pl_name")) else {
            continue;
        };
        if host.is_empty() || pl_name.is_empty() {
            continue;
        }
        out.push(SpectrumRow { host });
    }
    Ok(out)
}

#[derive(Clone)]
struct DetectionRow {
    host: String,
    species: String,
    pl_name: Option<String>,
    bibcode: String,
}

fn parse_detections(body: &str) -> Result<Vec<DetectionRow>, String> {
    let root = parse_json(body).ok_or_else(|| "detections: json absent".to_string())?;
    let JsonVal::Arr(rows) = &root else {
        return Err("detections: root is not an array".to_string());
    };
    let mut out = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (Some(host), Some(species), Some(bibcode)) = (
            jstr(row, "host"),
            jstr(row, "species"),
            jstr(row, "bibcode"),
        ) else {
            return Err(format!(
                "detections row {i}: host/species/bibcode absent — provenance incomplete"
            ));
        };
        if host.is_empty() || species.is_empty() || bibcode.is_empty() {
            return Err(format!(
                "detections row {i}: host/species/bibcode empty — provenance incomplete"
            ));
        }
        out.push(DetectionRow {
            host,
            species,
            pl_name: jstr(row, "pl_name").filter(|s| !s.is_empty()),
            bibcode,
        });
    }
    Ok(out)
}

fn parse_vizier_tsv(body: &str) -> Vec<HashMap<String, String>> {
    let lines: Vec<&str> = body
        .lines()
        .filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty())
        .collect();
    if lines.len() < 3 {
        return Vec::new();
    }
    let header: Vec<String> = lines[0].split('\t').map(|c| c.trim().to_string()).collect();
    let mut out = Vec::new();
    for line in &lines[2..] {
        if line.chars().all(|c| c == '-' || c.is_whitespace()) {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        let mut row = HashMap::new();
        for (i, name) in header.iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            if let Some(cell) = cells.get(i) {
                let v = cell.trim();
                if !v.is_empty() {
                    row.insert(name.clone(), v.to_string());
                }
            }
        }
        if !row.is_empty() {
            out.push(row);
        }
    }
    out
}

fn parse_ra(s: &str) -> Option<f64> {
    let t: Vec<&str> = s.split_whitespace().collect();
    if t.len() == 3 {
        let h: f64 = t[0].parse().ok()?;
        let m: f64 = t[1].parse().ok()?;
        let sec: f64 = t[2].parse().ok()?;
        let v = 15.0 * (h + m / 60.0 + sec / 3600.0);
        v.is_finite().then_some(v)
    } else if t.len() == 1 {
        t[0].parse::<f64>().ok().filter(|v| v.is_finite())
    } else {
        None
    }
}

fn parse_dec(s: &str) -> Option<f64> {
    let t: Vec<&str> = s.split_whitespace().collect();
    if t.len() == 3 {
        let sign = if t[0].starts_with('-') { -1.0 } else { 1.0 };
        let d: f64 = t[0]
            .trim_start_matches(|c| c == '+' || c == '-')
            .parse()
            .ok()?;
        let m: f64 = t[1].parse().ok()?;
        let sec: f64 = t[2].parse().ok()?;
        let v = sign * (d + m / 60.0 + sec / 3600.0);
        v.is_finite().then_some(v)
    } else if t.len() == 1 {
        t[0].parse::<f64>().ok().filter(|v| v.is_finite())
    } else {
        None
    }
}

fn ang_sep_arcsec(ra1: f64, de1: f64, ra2: f64, de2: f64) -> f64 {
    let pi = std::f64::consts::PI;
    let d2r = pi / 180.0;
    let p1 = de1 * d2r;
    let p2 = de2 * d2r;
    let dp = (de2 - de1) * d2r;
    let dl = (ra2 - ra1) * d2r;
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    let d = 2.0 * a.sqrt().asin() / d2r;
    d * 3600.0
}

fn num_cell(row: &HashMap<String, String>, col: &str) -> Option<f64> {
    row.get(col)
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

#[derive(Clone)]
struct CatalogRow {
    name: String,
    ra: f64,
    dec: f64,
    ch: Option<f64>,
    oh: Option<f64>,
    nh: Option<f64>,
    feh: Option<f64>,
    logrhk: Option<f64>,
    s_index: Option<f64>,
}

fn parse_catalog_rows(body: &str, with_activity: bool) -> Vec<CatalogRow> {
    let raw = parse_vizier_tsv(body);
    let mut out = Vec::new();
    for row in raw {
        let Some(name) = row.get("Name").cloned() else {
            continue;
        };
        let (Some(ra), Some(dec)) = (
            row.get("RAJ2000").and_then(|s| parse_ra(s)),
            row.get("DEJ2000").and_then(|s| parse_dec(s)),
        ) else {
            continue;
        };
        let logrhk = if with_activity {
            num_cell(&row, "logRhk")
        } else {
            None
        };
        let s_index = if with_activity {
            num_cell(&row, "S")
        } else {
            None
        };
        out.push(CatalogRow {
            name,
            ra,
            dec,
            ch: num_cell(&row, "[C/H]"),
            oh: num_cell(&row, "[O/H]"),
            nh: num_cell(&row, "[N/H]"),
            feh: num_cell(&row, "[Fe/H]"),
            logrhk,
            s_index,
        });
    }
    out
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

struct PolanskiRow {
    name: String,
    ch: Option<f64>,
    oh: Option<f64>,
    nh: Option<f64>,
    feh: Option<f64>,
    co: Option<f64>,
}

fn parse_polanski_csv(body: &str) -> Result<Vec<PolanskiRow>, String> {
    let mut header: Option<Vec<String>> = None;
    let mut out = Vec::new();
    for line in body.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if header.is_none() {
            header = Some(
                split_csv_line(l)
                    .into_iter()
                    .map(|s| s.trim().to_string())
                    .collect(),
            );
            continue;
        }
        let cols = split_csv_line(l);
        let Some(hdr) = &header else {
            continue;
        };
        let mut m: HashMap<&str, &str> = HashMap::new();
        for (i, key) in hdr.iter().enumerate() {
            if let Some(v) = cols.get(i) {
                m.insert(key.as_str(), v.trim());
            }
        }
        let Some(name) = m.get("Name") else {
            continue;
        };
        let num = |k: &str| {
            m.get(k)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        out.push(PolanskiRow {
            name: (*name).to_string(),
            ch: num("[C/H]"),
            oh: num("[O/H]"),
            nh: num("[N/H]"),
            feh: num("[Fe/H]"),
            co: num("C/O"),
        });
    }
    if header.is_none() {
        return Err("polanski csv: header absent".to_string());
    }
    Ok(out)
}

struct XraySurvey {
    key: &'static str,
    label: &'static str,
    source: &'static str,
    out_cols: &'static str,
    name_col: &'static str,
    ra_col: &'static str,
    dec_col: &'static str,
    flux_col: &'static str,
    band: &'static str,
    doi: &'static str,
}

const XRAY_SURVEYS: [XraySurvey; 3] = [
    XraySurvey {
        key: "xmm4",
        label: "XMM-Newton 4XMM-DR13 serendipitous",
        source: "IX/69/xmm4d13s",
        out_cols: "4XMM,RA_ICRS,DE_ICRS,Flux8",
        name_col: "4XMM",
        ra_col: "RA_ICRS",
        dec_col: "DE_ICRS",
        flux_col: "Flux8",
        band: "0.2-12 keV",
        doi: "IX/69/xmm4d13s",
    },
    XraySurvey {
        key: "erass1",
        label: "SRG/eROSITA eRASS1 main",
        source: "J/A+A/682/A34/erass1-m",
        out_cols: "IAUName,RA_ICRS,DE_ICRS,MLFlux1",
        name_col: "IAUName",
        ra_col: "RA_ICRS",
        dec_col: "DE_ICRS",
        flux_col: "MLFlux1",
        band: "0.2-2.3 keV",
        doi: "10.26093/cds/vizier.36820034",
    },
    XraySurvey {
        key: "2rxs",
        label: "ROSAT All-Sky 2RXS",
        source: "J/A+A/588/A103/cat2rxs",
        out_cols: "2RXS,RAJ2000,DEJ2000,Fluxp",
        name_col: "2RXS",
        ra_col: "RAJ2000",
        dec_col: "DEJ2000",
        flux_col: "Fluxp",
        band: "0.1-2.4 keV (power-law fit)",
        doi: "10.26093/cds/vizier.35880103",
    },
];

fn vizier_query_url(source: &str, cols: &str) -> String {
    format!(
        "{}?-source={}&-out={}&-out.max=unlimited",
        VIZIER_BASE,
        enc(source),
        enc(cols)
    )
}

fn vizier_cone_url(s: &XraySurvey, ra: f64, dec: f64, cone_arcsec: f64) -> String {
    format!(
        "{}?-source={}&-out={}&-out.max=8&-c.ra={:.8}&-c.dec={:.8}&-c.r={:.4}",
        VIZIER_BASE,
        enc(s.source),
        enc(s.out_cols),
        ra,
        dec,
        cone_arcsec / 60.0
    )
}

fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn budget_obj(
    host: &str,
    analysis: &str,
    catalog: &str,
    name: &str,
    row: &CatalogRow,
) -> Option<String> {
    let any = [row.ch, row.oh, row.nh, row.feh, row.logrhk, row.s_index]
        .iter()
        .any(|v| v.is_some());
    if !any {
        return None;
    }
    let mut fields = vec![
        format!("\"hostname\":\"{}\"", json_escape(host)),
        format!("\"analysis\":\"{}\"", json_escape(analysis)),
        format!("\"catalog\":\"{}\"", json_escape(catalog)),
        format!("\"catname\":\"{}\"", json_escape(name)),
    ];
    push_opt(&mut fields, "ch", row.ch);
    push_opt(&mut fields, "oh", row.oh);
    push_opt(&mut fields, "nh", row.nh);
    push_opt(&mut fields, "feh", row.feh);
    push_opt(&mut fields, "logrhk", row.logrhk);
    push_opt(&mut fields, "s_index", row.s_index);
    Some(format!("{{{}}}", fields.join(",")))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut detections_path = String::new();
    let mut workdir = String::new();
    let mut out_dir = String::new();
    let mut match_arcsec: Option<f64> = None;
    let mut xray_cone_arcsec: Option<f64> = None;
    let mut xray_assoc: Option<[f64; 3]> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--detections" => {
                i += 1;
                detections_path = args.get(i).cloned().unwrap_or(detections_path);
            }
            "--workdir" => {
                i += 1;
                workdir = args.get(i).cloned().unwrap_or(workdir);
            }
            "--out-dir" => {
                i += 1;
                out_dir = args.get(i).cloned().unwrap_or(out_dir);
            }
            "--match-arcsec" => {
                i += 1;
                match_arcsec = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0);
            }
            "--xray-cone-arcsec" => {
                i += 1;
                xray_cone_arcsec = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0);
            }
            "--xray-assoc-arcsec" => {
                i += 1;
                if let Some(spec) = args.get(i) {
                    let parts: Vec<&str> = spec.split(',').collect();
                    if parts.len() == 3 {
                        let vals: Option<Vec<f64>> = parts
                            .iter()
                            .map(|p| {
                                p.trim()
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|v| v.is_finite() && *v > 0.0)
                            })
                            .collect();
                        if let Some(v) = vals {
                            if v.len() == 3 {
                                xray_assoc = Some([v[0], v[1], v[2]]);
                            }
                        }
                    }
                }
            }
            other => {
                eprintln!("exoplanet_survey_compiler: unknown argument {other} — refused");
                std::process::exit(1);
            }
        }
        i += 1;
    }
    let (Some(match_arcsec), Some(xray_cone_arcsec), Some(xray_assoc)) =
        (match_arcsec, xray_cone_arcsec, xray_assoc)
    else {
        eprintln!(
            "exoplanet_survey_compiler: --match-arcsec, --xray-cone-arcsec and --xray-assoc-arcsec are mandatory — no default"
        );
        std::process::exit(1);
    };
    for (name, value) in [
        ("--detections", &detections_path),
        ("--workdir", &workdir),
        ("--out-dir", &out_dir),
    ] {
        if value.is_empty() {
            eprintln!("exoplanet_survey_compiler: {name} is mandatory — no default path");
            std::process::exit(1);
        }
    }
    if let Err(msg) = run(
        &detections_path,
        &workdir,
        &out_dir,
        match_arcsec,
        xray_cone_arcsec,
        xray_assoc,
    ) {
        eprintln!("exoplanet_survey_compiler: {msg}");
        std::process::exit(1);
    }
}

fn run(
    detections_path: &str,
    workdir: &str,
    out_dir: &str,
    match_arcsec: f64,
    xray_cone_arcsec: f64,
    xray_assoc: [f64; 3],
) -> Result<(), String> {
    let raw_dir = PathBuf::from(workdir);
    let compiled_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&raw_dir).map_err(|e| format!("mkdir {workdir}: {e}"))?;
    std::fs::create_dir_all(&compiled_dir).map_err(|e| format!("mkdir {out_dir}: {e}"))?;

    let mut index: Vec<IndexRow> = Vec::new();

    let det_bytes =
        std::fs::read(detections_path).map_err(|e| format!("detections {detections_path}: {e}"))?;
    let det_text = String::from_utf8(det_bytes.clone())
        .map_err(|_| format!("detections {detections_path}: not utf8"))?;
    let detections = parse_detections(&det_text)?;
    record(
        &mut index,
        &raw_dir,
        "detections.json",
        &format!("file:{detections_path}"),
        "per-row bibcode (see raw/detections.json)",
        &det_bytes,
        "literature claims registry: species presence claims attributed per row by bibcode; no numeric fields consumed",
    )?;

    let ps_url = format!(
        "{}?REQUEST=doQuery&LANG=ADQL&FORMAT=json&QUERY={}",
        NASA_TAP,
        enc(&format!("SELECT {PSCOMPPARS_COLS} FROM pscomppars"))
    );
    let ps_bytes = fetch_record(
        &mut index,
        &raw_dir,
        "pscomppars.json",
        &ps_url,
        "NExScI pscomppars TAP",
        "raw NASA Exoplanet Archive pscomppars rows (all hosts)",
    )?;
    let ps_text =
        String::from_utf8(ps_bytes.clone()).map_err(|_| "pscomppars: not utf8".to_string())?;
    let host_coords = parse_planet_json(&ps_text)?;

    let spectra_url = format!(
        "{}?REQUEST=doQuery&LANG=ADQL&FORMAT=json&QUERY={}",
        NASA_TAP,
        enc(SPECTRA_ADQL)
    );
    let spectra_bytes = fetch_record(
        &mut index,
        &raw_dir,
        "jwst_spectra.json",
        &spectra_url,
        "NExScI spectra TAP",
        "raw JWST NIRSpec/NIRISS/MIRI transmission spectra rows",
    )?;
    let spectra_text =
        String::from_utf8(spectra_bytes).map_err(|_| "jwst spectra: not utf8".to_string())?;
    let spectra = parse_spectra_json(&spectra_text)?;

    let brewer16_cols = "Name,SPOCS,RAJ2000,DEJ2000,[C/H],[O/H],[N/H],[Fe/H],logRhk,S";
    let brewer16_url = vizier_query_url("J/ApJS/225/32/stars", brewer16_cols);
    let brewer16_bytes = fetch_record(
        &mut index,
        &raw_dir,
        "brewer16.tsv",
        &brewer16_url,
        "10.26093/cds/vizier.22250032 / 2016ApJS..225...32B",
        "raw VizieR J/ApJS/225/32/stars full table (C/O/N/Fe abundances, S, logRhk)",
    )?;
    let brewer16_text =
        String::from_utf8(brewer16_bytes).map_err(|_| "brewer16: not utf8".to_string())?;
    let brewer16 = parse_catalog_rows(&brewer16_text, true);

    let brewer18_cols = "Name,SPOCS,RAJ2000,DEJ2000,[C/H],[O/H],[N/H],[Fe/H]";
    let brewer18_url = vizier_query_url("J/ApJS/237/38/abund", brewer18_cols);
    let brewer18_bytes = fetch_record(
        &mut index,
        &raw_dir,
        "brewer18.tsv",
        &brewer18_url,
        "10.26093/cds/vizier.22370038 / 2018ApJS..237...38B",
        "raw VizieR J/ApJS/237/38/abund full table (C/O/N/Fe abundances)",
    )?;
    let brewer18_text =
        String::from_utf8(brewer18_bytes).map_err(|_| "brewer18: not utf8".to_string())?;
    let brewer18 = parse_catalog_rows(&brewer18_text, false);

    let polanski_bytes = fetch_record(
        &mut index,
        &raw_dir,
        "polanski.csv",
        POLANSKI_URL,
        "10.3847/2515-5172/ac8676",
        "raw Polanski et al. 2022 KeckSpec CSV (25 JWST hosts)",
    )?;
    let polanski_text =
        String::from_utf8(polanski_bytes).map_err(|_| "polanski: not utf8".to_string())?;
    let polanski = parse_polanski_csv(&polanski_text)?;

    let mut det_out = String::from("[\n");
    for (i, d) in detections.iter().enumerate() {
        if i > 0 {
            det_out.push_str(",\n");
        }
        let mut fields = vec![
            format!("\"host\":\"{}\"", json_escape(&d.host)),
            format!("\"species\":\"{}\"", json_escape(&d.species)),
            format!("\"bibcode\":\"{}\"", json_escape(&d.bibcode)),
        ];
        push_str_opt(&mut fields, "pl_name", d.pl_name.as_deref());
        det_out.push_str(&format!("  {{{}}}", fields.join(", ")));
    }
    det_out.push_str("\n]\n");
    write_at(&compiled_dir, "detections.json", det_out.as_bytes())?;
    index.push(IndexRow {
        asset: "compiled/detections.json".to_string(),
        url: "compiled".to_string(),
        doi_or_bibcode: "-".to_string(),
        sha256: sha256_hex(det_out.as_bytes()),
        bytes: det_out.len(),
        retrieved_unix: unix_now(),
        note: "normalized runtime detection register".to_string(),
    });

    write_at(&compiled_dir, "params.json", &ps_bytes)?;
    index.push(IndexRow {
        asset: "compiled/params.json".to_string(),
        url: "compiled".to_string(),
        doi_or_bibcode: "NExScI pscomppars TAP".to_string(),
        sha256: sha256_hex(&ps_bytes),
        bytes: ps_bytes.len(),
        retrieved_unix: unix_now(),
        note: "raw pscomppars rows passed to the probe".to_string(),
    });

    let detection_hosts: BTreeSet<String> = detections.iter().map(|d| d.host.clone()).collect();
    let mut spectra_hosts: BTreeMap<String, Vec<&SpectrumRow>> = BTreeMap::new();
    for s in &spectra {
        spectra_hosts.entry(s.host.clone()).or_default().push(s);
    }
    let mut census_hosts: BTreeSet<String> = spectra_hosts.keys().cloned().collect();
    for h in &detection_hosts {
        census_hosts.insert(h.clone());
    }
    let mut census_out = String::from("[\n");
    for (i, host) in census_hosts.iter().enumerate() {
        if i > 0 {
            census_out.push_str(",\n");
        }
        let detected = detection_hosts.contains(host);
        let in_spectra = spectra_hosts.contains_key(host);
        let (class, note) = if detected {
            (
                "detection",
                if in_spectra {
                    String::new()
                } else {
                    "detection registry host absent from raw JWST transmission spectra table"
                        .to_string()
                },
            )
        } else {
            (
                "non_detection",
                "no published species detection in the literature registry (0 honored)".to_string(),
            )
        };
        let mut fields = vec![
            format!("\"hostname\":\"{}\"", json_escape(host)),
            format!("\"class\":\"{}\"", class),
        ];
        if !note.is_empty() {
            fields.push(format!("\"note\":\"{}\"", json_escape(&note)));
        }
        census_out.push_str(&format!("  {{{}}}", fields.join(", ")));
    }
    census_out.push_str("\n]\n");
    write_at(&compiled_dir, "census.json", census_out.as_bytes())?;
    index.push(IndexRow {
        asset: "compiled/census.json".to_string(),
        url: "compiled".to_string(),
        doi_or_bibcode: "NExScI spectra + detection registry".to_string(),
        sha256: sha256_hex(census_out.as_bytes()),
        bytes: census_out.len(),
        retrieved_unix: unix_now(),
        note: format!(
            "runtime census: {} spectra hosts, {} detection hosts, {} union hosts",
            spectra_hosts.len(),
            detection_hosts.len(),
            census_hosts.len()
        ),
    });

    let mut witness: Vec<String> = Vec::new();
    let mut n_brewer16 = 0usize;
    let mut n_brewer18 = 0usize;
    let mut n_polanski = 0usize;
    let mut n_xray = 0usize;
    let polanski_names: HashMap<&str, &PolanskiRow> =
        polanski.iter().map(|p| (p.name.as_str(), p)).collect();

    let nearest = |catalog: &[CatalogRow], host: &str| -> Option<(f64, usize)> {
        let coord = host_coords.get(host)?;
        let (Some(hra), Some(hdec)) = (coord.ra, coord.dec) else {
            return None;
        };
        let mut best: Option<(f64, usize)> = None;
        for (i, row) in catalog.iter().enumerate() {
            let sep = ang_sep_arcsec(hra, hdec, row.ra, row.dec);
            if sep <= match_arcsec && best.map(|b| sep < b.0).unwrap_or(true) {
                best = Some((sep, i));
            }
        }
        best
    };

    for host in &detection_hosts {
        if let Some((sep, idx)) = nearest(&brewer16, host) {
            let row = &brewer16[idx];
            if let Some(obj) = budget_obj(
                host,
                "J/ApJS/225/32/stars (Brewer et al. 2016; 2016ApJS..225...32B)",
                &brewer16_url,
                &row.name,
                row,
            ) {
                witness.push(obj);
                n_brewer16 += 1;
                eprintln!("brewer16 {host} -> {} offset {:.2}\"", row.name, sep);
            }
        }
        if let Some((sep, idx)) = nearest(&brewer18, host) {
            let row = &brewer18[idx];
            if let Some(obj) = budget_obj(
                host,
                "J/ApJS/237/38/abund (Brewer et al. 2018; 2018ApJS..237...38B)",
                &brewer18_url,
                &row.name,
                row,
            ) {
                witness.push(obj);
                n_brewer18 += 1;
                eprintln!("brewer18 {host} -> {} offset {:.2}\"", row.name, sep);
            }
        }
        if let Some(p) = polanski_names.get(host.as_str()) {
            let any = [p.ch, p.oh, p.nh, p.feh, p.co].iter().any(|v| v.is_some());
            if any {
                let mut fields = vec![
                    format!("\"hostname\":\"{}\"", json_escape(host)),
                    format!(
                        "\"analysis\":\"{}\"",
                        json_escape("Polanski et al. 2022 KeckSpec (10.3847/2515-5172/ac8676)")
                    ),
                    format!("\"catalog\":\"{}\"", json_escape(POLANSKI_URL)),
                    format!("\"catname\":\"{}\"", json_escape(&p.name)),
                ];
                push_opt(&mut fields, "ch", p.ch);
                push_opt(&mut fields, "oh", p.oh);
                push_opt(&mut fields, "nh", p.nh);
                push_opt(&mut fields, "feh", p.feh);
                push_opt(&mut fields, "co", p.co);
                witness.push(format!("{{{}}}", fields.join(",")));
                n_polanski += 1;
            }
        }

        let Some(coord) = host_coords.get(host) else {
            continue;
        };
        let (Some(hra), Some(hdec)) = (coord.ra, coord.dec) else {
            continue;
        };
        for (si, survey) in XRAY_SURVEYS.iter().enumerate() {
            let url = vizier_cone_url(survey, hra, hdec, xray_cone_arcsec);
            let asset = format!("xray/{}_{}.tsv", survey.key, safe_name(host));
            let body = match fetch_url(&url) {
                Ok(bytes) => {
                    record(
                        &mut index,
                        &raw_dir,
                        &asset,
                        &url,
                        survey.doi,
                        &bytes,
                        &format!(
                            "raw {} cone query radius {:.2}\" around {host}",
                            survey.label, xray_cone_arcsec
                        ),
                    )?;
                    String::from_utf8(bytes).map_err(|_| format!("{asset}: not utf8"))?
                }
                Err(e) => {
                    index.push(IndexRow {
                        asset: format!("raw/{asset}"),
                        url,
                        doi_or_bibcode: survey.doi.to_string(),
                        sha256: "absent".to_string(),
                        bytes: 0,
                        retrieved_unix: unix_now(),
                        note: format!("fetch refused: {e}"),
                    });
                    continue;
                }
            };
            let rows = parse_vizier_tsv(&body);
            let mut best: Option<(f64, String, f64)> = None;
            for row in &rows {
                let (Some(sra), Some(sdec)) =
                    (num_cell(row, survey.ra_col), num_cell(row, survey.dec_col))
                else {
                    continue;
                };
                let sep = ang_sep_arcsec(hra, hdec, sra, sdec);
                if sep > xray_assoc[si] {
                    continue;
                }
                let Some(flux) = num_cell(row, survey.flux_col).filter(|v| *v > 0.0) else {
                    continue;
                };
                let name = match row.get(survey.name_col).filter(|n| !n.is_empty()) {
                    Some(n) => n.clone(),
                    None => format!("{} {:.4} {:.4}", survey.key, sra, sdec),
                };
                if best.as_ref().map(|b| sep < b.0).unwrap_or(true) {
                    best = Some((sep, name, flux));
                }
            }
            if let Some((sep, name, flux)) = best {
                let lx = coord.sy_dist.and_then(|d| {
                    let d_cm = d * PC_CM;
                    let lx = 4.0 * std::f64::consts::PI * d_cm * d_cm * flux;
                    (lx.is_finite() && lx > 0.0).then_some(lx)
                });
                let mut fields = vec![
                    format!("\"hostname\":\"{}\"", json_escape(host)),
                    format!(
                        "\"analysis\":\"{}\"",
                        json_escape(&format!("{} ({})", survey.label, survey.band))
                    ),
                    format!("\"catalog\":\"{}\"", json_escape(survey.source)),
                    format!("\"catname\":\"{}\"", json_escape(&name)),
                ];
                push_opt(&mut fields, "fx", Some(flux));
                push_opt(&mut fields, "lx", lx);
                fields.push(format!(
                    "\"note\":\"{}\"",
                    json_escape(&format!(
                        "F_X = {} {}; offset {:.1}\" (raw VizieR cone)",
                        survey.flux_col, survey.source, sep
                    ))
                ));
                witness.push(format!("{{{}}}", fields.join(",")));
                n_xray += 1;
            }
        }
    }

    let mut witness_out = String::from("[\n");
    for (i, row) in witness.iter().enumerate() {
        if i > 0 {
            witness_out.push_str(",\n");
        }
        witness_out.push_str("  ");
        witness_out.push_str(row);
    }
    witness_out.push_str("\n]\n");
    if parse_json(&witness_out).is_none() {
        return Err("witness output roundtrip parse failed".to_string());
    }
    write_at(&compiled_dir, "witness.json", witness_out.as_bytes())?;
    index.push(IndexRow {
        asset: "compiled/witness.json".to_string(),
        url: "compiled".to_string(),
        doi_or_bibcode: "Brewer 2016 + Brewer 2018 + Polanski 2022 + VizieR X-ray".to_string(),
        sha256: sha256_hex(witness_out.as_bytes()),
        bytes: witness_out.len(),
        retrieved_unix: unix_now(),
        note: format!(
            "runtime witness: {n_brewer16} brewer16 rows, {n_brewer18} brewer18 rows, {n_polanski} polanski rows, {n_xray} X-ray rows; match radius {match_arcsec:.2}\", X-ray cone {xray_cone_arcsec:.2}\", association radii {:.2}/{:.2}/{:.2}\"",
            xray_assoc[0], xray_assoc[1], xray_assoc[2]
        ),
    });

    let mut idx_out =
        String::from("asset\turl\tdoi_or_bibcode\tsha256\tbytes\tretrieved_unix\tnote\n");
    for r in &index {
        idx_out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            r.asset.replace('\t', " "),
            r.url.replace('\t', " "),
            r.doi_or_bibcode.replace('\t', " "),
            r.sha256,
            r.bytes,
            r.retrieved_unix,
            r.note.replace('\t', " ")
        ));
    }
    write_at(&compiled_dir, "INDEX.tsv", idx_out.as_bytes())?;
    eprintln!(
        "compiled: {} detections, {} spectra rows ({} hosts), {} detection hosts, witness rows: brewer16={} brewer18={} polanski={} xray={}, INDEX rows {}",
        detections.len(),
        spectra.len(),
        spectra_hosts.len(),
        detection_hosts.len(),
        n_brewer16,
        n_brewer18,
        n_polanski,
        n_xray,
        index.len()
    );
    Ok(())
}
