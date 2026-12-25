use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::{JsonVal, parse_json};
use std::collections::HashMap;
use std::io::Write;
use std::process::Command;

const STAR_BIN_STRIDE: usize = 56;
const PENDING_SIGMA_PAD: f32 = 0.0;
const MAG_LO: f64 = 1.94;
const MAG_HI: f64 = 11.5;
const HIP_BRIGHT_LIMIT: f64 = 1.94;
const HIP_RV_BATCH: usize = 500;
const DEFAULT_MAX_ROWS: usize = 90_000;
const DEFAULT_POLL_TIMEOUT_S: u64 = 1800;
const POLL_STEP_S: u64 = 5;
const TAP_FROM: &str = "gaiadr3.gaia_source_lite AS t JOIN external.gaiaedr3_distance AS j ON t.source_id = j.source_id";
const TAP_COLUMNS: [&str; 13] = [
    "t.ra AS ra",
    "t.dec AS dec",
    "t.pmra AS pmra",
    "t.pmdec AS pmdec",
    "t.phot_g_mean_mag AS mag",
    "j.r_med_geo AS dist_pc",
    "t.phot_bp_mean_mag AS bpmag",
    "t.phot_rp_mean_mag AS rpmag",
    "t.radial_velocity AS rv",
    "t.pmra_error AS pmra_err",
    "t.pmdec_error AS pmdec_err",
    "j.r_lo_geo AS rlo",
    "j.r_hi_geo AS rhi",
];

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split('/').next()?;
    Some(format!("{scheme}://{host}"))
}

fn tap_async_url(sync_root: &str) -> String {
    if let Some(prefix) = sync_root.strip_suffix("/tap/sync") {
        format!("{prefix}/tap/async")
    } else if sync_root.ends_with("/tap/async") {
        sync_root.to_string()
    } else {
        format!("{}/tap/async", sync_root.trim_end_matches('/'))
    }
}

fn uws_phase(job: &str) -> Option<String> {
    let out = Command::new("curl")
        .arg("-sS")
        .arg("-m")
        .arg("60")
        .arg(format!("{job}/phase"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout)
        .ok()
        .map(|s| s.trim().to_string())
}

fn uws_detail(job: &str) -> Option<String> {
    let out = Command::new("curl")
        .arg("-sS")
        .arg("-m")
        .arg("60")
        .arg(job)
        .output()
        .ok()?;
    let body = String::from_utf8_lossy(&out.stdout);
    for tag in ["errorSummary", "message"] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        if let Some((_, rest)) = body.split_once(&open)
            && let Some((value, _)) = rest.split_once(&close)
        {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn tap_async_once(sync_root: &str, adql: &str, poll_timeout_s: u64) -> Option<String> {
    let async_url = tap_async_url(sync_root);
    let origin = origin_of(sync_root)?;
    let out = Command::new("curl")
        .arg("-sS")
        .arg("-D")
        .arg("-")
        .arg("-o")
        .arg("/dev/null")
        .arg("-m")
        .arg("120")
        .arg("-X")
        .arg("POST")
        .arg("--data-urlencode")
        .arg("REQUEST=doQuery")
        .arg("--data-urlencode")
        .arg("LANG=ADQL")
        .arg("--data-urlencode")
        .arg("FORMAT=json")
        .arg("--data-urlencode")
        .arg(format!("QUERY={adql}"))
        .arg(&async_url)
        .output()
        .ok()?;
    let headers = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        eprintln!(
            "tap async submit returned {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return None;
    }
    let location = headers
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("location:"))
        .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()))?;
    let job = if location.starts_with("http") {
        location
    } else if location.starts_with('/') {
        format!("{origin}{location}")
    } else {
        format!("{origin}/{location}")
    };
    eprintln!("tap async job: {job}");
    let mut run_posted = false;
    let mut waited = 0u64;
    loop {
        let phase = match uws_phase(&job) {
            Some(p) => p,
            None => {
                eprintln!("tap async phase read returned void at {job}");
                return None;
            }
        };
        if phase == "COMPLETED" {
            let result = Command::new("curl")
                .arg("-sS")
                .arg("-m")
                .arg("900")
                .arg(format!("{job}/results/result"))
                .output()
                .ok()?;
            if !result.status.success() {
                eprintln!(
                    "tap async result returned {}: {}",
                    result.status,
                    String::from_utf8_lossy(&result.stderr).trim()
                );
                return None;
            }
            let body = String::from_utf8(result.stdout).ok()?;
            if body.trim().is_empty() {
                eprintln!("tap async result is empty at {job}");
                return None;
            }
            return Some(body);
        }
        if phase == "ERROR" || phase == "ABORTED" || phase == "FAILED" {
            let detail = match uws_detail(&job) {
                Some(d) => d,
                None => String::from("no detail in the job document"),
            };
            eprintln!("tap async job phase {phase}: {detail}");
            return None;
        }
        if (phase == "PENDING" || phase == "QUEUED") && !run_posted {
            let run = Command::new("curl")
                .arg("-sS")
                .arg("-o")
                .arg("/dev/null")
                .arg("-m")
                .arg("60")
                .arg("-X")
                .arg("POST")
                .arg("--data-urlencode")
                .arg("PHASE=RUN")
                .arg(format!("{job}/phase"))
                .output()
                .ok()?;
            if !run.status.success() {
                eprintln!(
                    "tap async RUN post returned {}: {}",
                    run.status,
                    String::from_utf8_lossy(&run.stderr).trim()
                );
                return None;
            }
            run_posted = true;
        }
        if waited >= poll_timeout_s {
            eprintln!("tap async job {job} still in phase {phase} after {poll_timeout_s} s");
            return None;
        }
        std::thread::sleep(std::time::Duration::from_secs(POLL_STEP_S));
        waited += POLL_STEP_S;
    }
}

fn tap_query(sync_root: &str, adql: &str, poll_timeout_s: u64) -> Option<String> {
    for attempt in 0..3 {
        if let Some(body) = tap_async_once(sync_root, adql, poll_timeout_s) {
            return Some(body);
        }
        eprintln!(
            "tap query attempt {} returned void — retrying in 15 s",
            attempt + 1
        );
        if attempt < 2 {
            std::thread::sleep(std::time::Duration::from_secs(15));
        }
    }
    None
}

fn tap_json_rows(body: &str) -> Option<(Vec<String>, Vec<Vec<JsonVal>>)> {
    let parsed = parse_json(body)?;
    let JsonVal::Obj(root) = parsed else {
        return None;
    };
    let names: Vec<String> = match root.get("metadata") {
        Some(JsonVal::Arr(meta)) => meta
            .iter()
            .filter_map(|m| match m {
                JsonVal::Obj(o) => match o.get("name") {
                    Some(JsonVal::Str(s)) => Some(s.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect(),
        _ => return None,
    };
    if names.is_empty() {
        return None;
    }
    let Some(JsonVal::Arr(data)) = root.get("data") else {
        return None;
    };
    let mut rows = Vec::with_capacity(data.len());
    for row in data {
        match row {
            JsonVal::Arr(cells) => rows.push(cells.clone()),
            JsonVal::Obj(o) => rows.push(
                names
                    .iter()
                    .map(|n| o.get(n).cloned().unwrap_or(JsonVal::Null))
                    .collect(),
            ),
            _ => {}
        }
    }
    Some((names, rows))
}

fn cell_f64(v: &JsonVal) -> Option<f64> {
    match v {
        JsonVal::Num(x) => Some(*x),
        JsonVal::Str(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn cell_i32(v: &JsonVal) -> Option<i32> {
    match v {
        JsonVal::Num(x) if x.is_finite() => Some(*x as i32),
        JsonVal::Str(s) => s.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn tap_count(sync_root: &str, adql: &str, poll_timeout_s: u64) -> Option<usize> {
    let body = tap_query(sync_root, adql, poll_timeout_s)?;
    let (names, rows) = tap_json_rows(&body)?;
    let idx = names.iter().position(|n| n.eq_ignore_ascii_case("n"))?;
    let v = rows.first()?.get(idx).and_then(cell_f64)?;
    if !v.is_finite() || v < 0.0 || (v - v.round()).abs() > 1e-6 {
        return None;
    }
    Some(v.round() as usize)
}

fn mag_lit(v: f64) -> String {
    format!("{v:.9}")
}

fn plan_bands(
    sync_root: &str,
    lo: f64,
    hi: f64,
    max_rows: usize,
    poll_timeout_s: u64,
) -> Option<Vec<(f64, f64, usize)>> {
    let mut stack = vec![(lo, hi)];
    let mut bands = Vec::new();
    while let Some((a, b)) = stack.pop() {
        let adql = format!(
            "SELECT COUNT(*) AS n FROM {TAP_FROM} WHERE t.phot_g_mean_mag >= {} AND t.phot_g_mean_mag < {}",
            mag_lit(a),
            mag_lit(b)
        );
        let mut count = None;
        for attempt in 0..3 {
            if let Some(n) = tap_count(sync_root, &adql, poll_timeout_s) {
                count = Some(n);
                break;
            }
            eprintln!(
                "band [{:.6}, {:.6}) count attempt {} returned void",
                a,
                b,
                attempt + 1
            );
        }
        let n = count?;
        eprintln!("count [{:.6}, {:.6}) = {n}", a, b);
        if n == 0 {
            continue;
        }
        if n > max_rows {
            let width = b - a;
            if width <= 1e-7 {
                eprintln!(
                    "band [{:.9}, {:.9}) carries {n} rows > max {max_rows} at width {width:.3e} — the band cannot be split further",
                    a, b
                );
                return None;
            }
            let mid = a + width / 2.0;
            stack.push((mid, b));
            stack.push((a, mid));
            continue;
        }
        bands.push((a, b, n));
    }
    bands.sort_by(|x, y| x.0.total_cmp(&y.0));
    if bands.is_empty() {
        return Some(bands);
    }
    let mut cursor = lo;
    for &(a, b, n) in &bands {
        if (a - cursor).abs() > 1e-9 || b <= a || n > max_rows {
            eprintln!(
                "band plan breaks coverage at [{a:.9}, {b:.9}) from cursor {cursor:.9} — no bin written"
            );
            return None;
        }
        cursor = b;
    }
    if (cursor - hi).abs() > 1e-9 {
        eprintln!("band plan ends at {cursor:.9}, not at {hi:.9} — no bin written");
        return None;
    }
    Some(bands)
}

fn sigma_slot(v: Option<f64>) -> f32 {
    match v {
        Some(x) if x.is_finite() && x > 0.0 => x as f32,
        _ => PENDING_SIGMA_PAD,
    }
}

fn sigma_plx_from_bj(r_lo: Option<f64>, r_hi: Option<f64>) -> Option<f64> {
    match (r_lo, r_hi) {
        (Some(lo), Some(hi)) if lo.is_finite() && hi.is_finite() && lo > 0.0 && hi > 0.0 => {
            let v = 0.5 * (1000.0 / lo - 1000.0 / hi);
            if v.is_finite() && v > 0.0 {
                Some(v)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn encode_star(
    ra: f64,
    dec: f64,
    pmra: f64,
    pmdec: f64,
    plx_mas: f64,
    mag: f64,
    color_index: f64,
    rv_m_s: f64,
    sigma_plx: Option<f64>,
    sigma_pmra: Option<f64>,
    sigma_pmdec: Option<f64>,
) -> Option<Vec<u8>> {
    if !ra.is_finite()
        || !dec.is_finite()
        || !pmra.is_finite()
        || !pmdec.is_finite()
        || !plx_mas.is_finite()
        || !(plx_mas > 0.0)
        || !mag.is_finite()
        || !color_index.is_finite()
        || !rv_m_s.is_finite()
    {
        return None;
    }
    let flux = 10f64.powf(-0.4 * mag) as f32;
    let mut out = Vec::with_capacity(STAR_BIN_STRIDE);
    out.extend_from_slice(&ra.to_le_bytes());
    out.extend_from_slice(&dec.to_le_bytes());
    out.extend_from_slice(&(pmra as f32).to_le_bytes());
    out.extend_from_slice(&(pmdec as f32).to_le_bytes());
    out.extend_from_slice(&(plx_mas as f32).to_le_bytes());
    out.extend_from_slice(&(mag as f32).to_le_bytes());
    out.extend_from_slice(&flux.to_le_bytes());
    out.extend_from_slice(&(color_index as f32).to_le_bytes());
    out.extend_from_slice(&(rv_m_s as f32).to_le_bytes());
    out.extend_from_slice(&sigma_slot(sigma_plx).to_le_bytes());
    out.extend_from_slice(&sigma_slot(sigma_pmra).to_le_bytes());
    out.extend_from_slice(&sigma_slot(sigma_pmdec).to_le_bytes());
    Some(out)
}

fn star_record_from_row(cells: &[JsonVal], columns: &[(String, usize)]) -> Option<Vec<u8>> {
    let get = |key: &str| -> Option<f64> {
        columns
            .iter()
            .find(|(name, _)| name == key)
            .and_then(|(_, idx)| cells.get(*idx))
            .and_then(cell_f64)
    };
    let ra = get("ra")?;
    let dec = get("dec")?;
    let dist_pc = get("dist_pc")?;
    let mag = get("mag")?;
    let pmra = get("pmra")?;
    let pmdec = get("pmdec")?;
    if !dist_pc.is_finite()
        || !(dist_pc > 0.0)
        || !ra.is_finite()
        || !dec.is_finite()
        || !mag.is_finite()
        || !pmra.is_finite()
        || !pmdec.is_finite()
    {
        return None;
    }
    let bpmag = get("bpmag")?;
    let rpmag = get("rpmag")?;
    if !bpmag.is_finite() || !rpmag.is_finite() {
        return None;
    }
    let rv_km_s = get("rv")?;
    if !rv_km_s.is_finite() {
        return None;
    }
    let plx_mas = 1000.0 / dist_pc;
    let sigma_plx = sigma_plx_from_bj(get("rlo"), get("rhi"));
    encode_star(
        ra,
        dec,
        pmra,
        pmdec,
        plx_mas,
        mag,
        bpmag - rpmag,
        rv_km_s * 1000.0,
        sigma_plx,
        get("pmra_err"),
        get("pmdec_err"),
    )
}

fn field(line: &[u8], lo: usize, hi: usize) -> Option<&str> {
    std::str::from_utf8(line.get(lo - 1..hi)?).ok()
}

fn num(line: &[u8], lo: usize, hi: usize) -> Option<f64> {
    field(line, lo, hi)?.trim().parse::<f64>().ok()
}

fn propagate(ra: f64, dec: f64, pm_ra: f64, pm_de: f64, dt_yr: f64) -> (f64, f64) {
    let dec_rad = dec.to_radians();
    let ra_j = ra + pm_ra / (3.6e6 * dec_rad.cos().max(1e-6)) * dt_yr;
    let dec_j = dec + pm_de / 3.6e6 * dt_yr;
    (ra_j, dec_j)
}

fn bv_to_bp_rp(bv: f64) -> f64 {
    if !bv.is_finite() {
        return 0.0;
    }
    let x = bv.clamp(-0.5, 3.5);
    0.06483 + 1.575 * x - 0.7815 * x.powi(2) + 0.5707 * x.powi(3) - 0.176 * x.powi(4)
        + 0.01916 * x.powi(5)
}

struct BrightRow {
    hip: i32,
    ra: f64,
    dec: f64,
    pmra: f64,
    pmdec: f64,
    plx: f64,
    mag: f64,
    bp_rp: Option<f64>,
    sig_plx: Option<f64>,
    sig_pmra: Option<f64>,
    sig_pmdec: Option<f64>,
}

fn load_hip_bright(bytes: &[u8]) -> Vec<BrightRow> {
    let text = String::from_utf8_lossy(bytes);
    let mut rows = Vec::new();
    for line in text.lines() {
        let b = line.as_bytes();
        if b.len() < 140 {
            continue;
        }
        let (Some(ra), Some(dec)) = (num(b, 52, 63), num(b, 65, 76)) else {
            continue;
        };
        let Some(plx) = num(b, 80, 86) else {
            continue;
        };
        let Some(vmag) = num(b, 42, 46) else {
            continue;
        };
        if !(plx > 0.0) || !(vmag < HIP_BRIGHT_LIMIT) {
            continue;
        }
        let hip = match field(b, 9, 14).and_then(|s| s.trim().parse::<i32>().ok()) {
            Some(h) => h,
            None => continue,
        };
        let Some(pm_ra) = num(b, 88, 95) else {
            continue;
        };
        let Some(pm_de) = num(b, 97, 104) else {
            continue;
        };
        let bp_rp = num(b, 246, 251).map(bv_to_bp_rp);
        let sig_plx = num(b, 120, 125).filter(|v| v.is_finite() && *v > 0.0);
        let sig_pmra = num(b, 127, 132).filter(|v| v.is_finite() && *v > 0.0);
        let sig_pmdec = num(b, 134, 139).filter(|v| v.is_finite() && *v > 0.0);
        let (ra_j, dec_j) = propagate(ra, dec, pm_ra, pm_de, 8.75);
        if !ra_j.is_finite() || !dec_j.is_finite() {
            continue;
        }
        rows.push(BrightRow {
            hip,
            ra: ra_j,
            dec: dec_j,
            pmra: pm_ra,
            pmdec: pm_de,
            plx,
            mag: vmag,
            bp_rp,
            sig_plx,
            sig_pmra,
            sig_pmdec,
        });
    }
    rows
}

fn crossmatch_rv(sync_root: &str, hips: &[i32], poll_timeout_s: u64) -> Option<HashMap<i32, f64>> {
    let mut out = HashMap::new();
    for chunk in hips.chunks(HIP_RV_BATCH) {
        let ids = chunk
            .iter()
            .map(|h| format!("'{h}'"))
            .collect::<Vec<_>>()
            .join(",");
        let adql = format!(
            "SELECT t.original_ext_source_id, g.radial_velocity FROM gaiadr3.hipparcos2_best_neighbour AS t JOIN gaiadr3.gaia_source AS g ON t.source_id = g.source_id WHERE t.original_ext_source_id IN ({ids}) AND g.radial_velocity IS NOT NULL AND t.angular_distance < 1.5"
        );
        let mut body = None;
        for attempt in 0..3 {
            if let Some(b) = tap_query(sync_root, &adql, poll_timeout_s) {
                body = Some(b);
                break;
            }
            eprintln!(
                "bright rv crossmatch batch attempt {} returned void",
                attempt + 1
            );
            std::thread::sleep(std::time::Duration::from_secs(15));
        }
        let body = body?;
        let (names, rows) = tap_json_rows(&body)?;
        let i_hip = names
            .iter()
            .position(|n| n.eq_ignore_ascii_case("original_ext_source_id"))?;
        let i_rv = names
            .iter()
            .position(|n| n.eq_ignore_ascii_case("radial_velocity"))?;
        for row in &rows {
            let Some(hip) = row.get(i_hip).and_then(cell_i32) else {
                continue;
            };
            let Some(rv) = row.get(i_rv).and_then(cell_f64) else {
                continue;
            };
            if rv.is_finite() {
                out.insert(hip, rv * 1000.0);
            }
        }
    }
    Some(out)
}

fn mag_key(record: &[u8]) -> Option<f32> {
    let m = f32::from_le_bytes([record[28], record[29], record[30], record[31]]);
    m.is_finite().then_some(m)
}

fn sort_records_by_magnitude(records: &mut Vec<Vec<u8>>) {
    records.sort_by(|a, b| match (mag_key(a), mag_key(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
}

struct BandLog {
    lo: f64,
    hi: f64,
    count: usize,
    rows: usize,
    accepted: usize,
    skipped: usize,
    sha256: String,
    bytes: usize,
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            eprintln!(
                "--out <star bin> absent — usage: gaia_dr3_stars_compiler --tap URL --hip-main URL_OR_PATH --out inputs/dr3_stars.bin [--manifest PATH] [--max-rows N]"
            );
            std::process::exit(2);
        }
    };
    let tap = match arg_value(&args, "--tap") {
        Some(v) => v,
        None => {
            eprintln!("--tap <ESA Gaia TAP sync URL> absent");
            std::process::exit(2);
        }
    };
    let hip_spec = match arg_value(&args, "--hip-main") {
        Some(v) => v,
        None => {
            eprintln!(
                "--hip-main <hip_main.dat URL or path> absent — the bright-star union V < 1.94 stays uncovered"
            );
            std::process::exit(2);
        }
    };
    let manifest_path = arg_value(&args, "--manifest");
    let max_rows = match arg_value(&args, "--max-rows").and_then(|v| v.parse::<usize>().ok()) {
        Some(v) if v > 0 => v,
        Some(_) => {
            eprintln!("--max-rows 0 carries no row cap");
            std::process::exit(2);
        }
        None => {
            eprintln!("--max-rows absent — {DEFAULT_MAX_ROWS} stands, named here");
            DEFAULT_MAX_ROWS
        }
    };
    let poll_timeout_s =
        match arg_value(&args, "--poll-timeout").and_then(|v| v.parse::<u64>().ok()) {
            Some(v) if v > 0 => v,
            Some(_) => {
                eprintln!("--poll-timeout 0 carries no poll window");
                std::process::exit(2);
            }
            None => {
                eprintln!("--poll-timeout absent — {DEFAULT_POLL_TIMEOUT_S} s stands");
                DEFAULT_POLL_TIMEOUT_S
            }
        };

    let bands = match plan_bands(&tap, MAG_LO, MAG_HI, max_rows, poll_timeout_s) {
        Some(v) => v,
        None => {
            eprintln!("magnitude band plan returned void — no bin written");
            std::process::exit(1);
        }
    };
    println!(
        "=== Gaia DR3 raw star compiler: TAP {tap}, bands [{MAG_LO}, {MAG_HI}), max rows {max_rows}, {} bands ===",
        bands.len()
    );
    let columns_sql = TAP_COLUMNS.join(", ");
    let mut records: Vec<Vec<u8>> = Vec::new();
    let mut band_logs: Vec<BandLog> = Vec::new();
    let mut total_rows = 0usize;
    let mut total_accepted = 0usize;
    let mut total_skipped = 0usize;
    for &(lo, hi, count) in &bands {
        let adql = format!(
            "SELECT TOP {count} {columns_sql} FROM {TAP_FROM} WHERE t.phot_g_mean_mag >= {} AND t.phot_g_mean_mag < {}",
            mag_lit(lo),
            mag_lit(hi)
        );
        let mut pair = None;
        for attempt in 0..3 {
            let Some(body) = tap_query(&tap, &adql, poll_timeout_s) else {
                eprintln!(
                    "band [{lo:.6}, {hi:.6}) row query attempt {} returned void",
                    attempt + 1
                );
                std::thread::sleep(std::time::Duration::from_secs(15));
                continue;
            };
            let Some((names, rows)) = tap_json_rows(&body) else {
                eprintln!(
                    "band [{lo:.6}, {hi:.6}) attempt {} carried no JSON rows",
                    attempt + 1
                );
                continue;
            };
            if rows.len() != count {
                eprintln!(
                    "band [{lo:.6}, {hi:.6}) returned {} rows, count query said {count} — the band stays incomplete",
                    rows.len()
                );
                continue;
            }
            pair = Some((names, rows));
            break;
        }
        let Some((names, rows)) = pair else {
            eprintln!("band [{lo:.6}, {hi:.6}) returned void after 3 attempts — no bin written");
            std::process::exit(1);
        };
        let columns: Vec<(String, usize)> = [
            "ra",
            "dec",
            "pmra",
            "pmdec",
            "mag",
            "dist_pc",
            "bpmag",
            "rpmag",
            "rv",
            "pmra_err",
            "pmdec_err",
            "rlo",
            "rhi",
        ]
        .iter()
        .filter_map(|key| {
            names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(key))
                .map(|i| ((*key).to_string(), i))
        })
        .collect();
        for key in [
            "ra",
            "dec",
            "pmra",
            "pmdec",
            "mag",
            "dist_pc",
            "bpmag",
            "rpmag",
            "rv",
            "pmra_err",
            "pmdec_err",
            "rlo",
            "rhi",
        ] {
            if !columns.iter().any(|(k, _)| k.as_str() == key) {
                eprintln!("band [{lo:.6}, {hi:.6}) carries no column {key}; available: {names:?}");
                std::process::exit(1);
            }
        }
        let mut band_bytes = Vec::new();
        let mut accepted = 0usize;
        for row in &rows {
            match star_record_from_row(row, &columns) {
                Some(rec) => {
                    band_bytes.extend_from_slice(&rec);
                    accepted += 1;
                }
                None => {}
            }
        }
        let band_sha = sha256_hex(&band_bytes);
        let skipped = rows.len() - accepted;
        println!(
            "band [{lo:.6}, {hi:.6}): count {count}, rows {}, accepted {accepted}, skipped {skipped}, bytes {}, sha256 {band_sha}",
            rows.len(),
            band_bytes.len()
        );
        band_logs.push(BandLog {
            lo,
            hi,
            count,
            rows: rows.len(),
            accepted,
            skipped,
            sha256: band_sha,
            bytes: band_bytes.len(),
        });
        total_rows += rows.len();
        total_accepted += accepted;
        total_skipped += skipped;
        let mut pos = 0usize;
        while pos < band_bytes.len() {
            records.push(band_bytes[pos..pos + STAR_BIN_STRIDE].to_vec());
            pos += STAR_BIN_STRIDE;
        }
    }

    let hip_bytes = match omegaflow::archivar::fetch::read_bytes_source(&hip_spec) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("hip_main {hip_spec} returned void: {err}");
            std::process::exit(1);
        }
    };
    let hip_rows = load_hip_bright(&hip_bytes);
    let hips: Vec<i32> = hip_rows.iter().map(|r| r.hip).collect();
    let rv_map = match crossmatch_rv(&tap, &hips, poll_timeout_s) {
        Some(m) => m,
        None => {
            eprintln!("bright-star Gaia radial-velocity crossmatch returned void — no bin written");
            std::process::exit(1);
        }
    };
    let mut bright_bytes = Vec::new();
    let mut bright_accepted = 0usize;
    let mut bright_skipped = 0usize;
    for row in &hip_rows {
        let Some(&rv) = rv_map.get(&row.hip) else {
            bright_skipped += 1;
            continue;
        };
        let Some(bp_rp) = row.bp_rp else {
            bright_skipped += 1;
            continue;
        };
        let Some(rec) = encode_star(
            row.ra,
            row.dec,
            row.pmra,
            row.pmdec,
            row.plx,
            row.mag,
            bp_rp,
            rv,
            row.sig_plx,
            row.sig_pmra,
            row.sig_pmdec,
        ) else {
            bright_skipped += 1;
            continue;
        };
        bright_bytes.extend_from_slice(&rec);
        bright_accepted += 1;
    }
    let bright_sha = sha256_hex(&bright_bytes);
    println!(
        "hip_main bright V < {HIP_BRIGHT_LIMIT}: {} rows, rv matched {}, accepted {bright_accepted}, skipped {bright_skipped}, bytes {}, sha256 {bright_sha}",
        hip_rows.len(),
        rv_map.len(),
        bright_bytes.len()
    );
    let mut pos = 0usize;
    while pos < bright_bytes.len() {
        records.push(bright_bytes[pos..pos + STAR_BIN_STRIDE].to_vec());
        pos += STAR_BIN_STRIDE;
    }

    sort_records_by_magnitude(&mut records);
    let mut withheld = false;
    if !records.is_empty() && records.len() % 11 == 0 {
        records.pop();
        withheld = true;
    }
    let total = records.len();
    let mut bytes = Vec::with_capacity(total * STAR_BIN_STRIDE);
    for rec in &records {
        bytes.extend_from_slice(rec);
    }
    let sha = sha256_hex(&bytes);
    if let Some(parent) = std::path::Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::File::create(&out).and_then(|mut f| f.write_all(&bytes)) {
        Ok(()) => {}
        Err(err) => {
            eprintln!("write {out} returned void: {err}");
            std::process::exit(1);
        }
    }
    println!(
        "compiled {total} star records ({} bytes) → {out}; gaia rows {total_rows}, accepted {total_accepted}, skipped {total_skipped}; bright accepted {bright_accepted}, skipped {bright_skipped}; trailing record withheld {withheld}; sha256 {sha}",
        bytes.len()
    );
    if let Some(path) = manifest_path {
        let mut bands_json = String::from("[");
        for (i, b) in band_logs.iter().enumerate() {
            if i > 0 {
                bands_json.push(',');
            }
            bands_json.push_str(&format!(
                "\n    {{\"lo\": {}, \"hi\": {}, \"count\": {}, \"rows\": {}, \"accepted\": {}, \"skipped\": {}, \"bytes\": {}, \"sha256\": \"{}\"}}",
                mag_lit(b.lo),
                mag_lit(b.hi),
                b.count,
                b.rows,
                b.accepted,
                b.skipped,
                b.bytes,
                b.sha256
            ));
        }
        if !band_logs.is_empty() {
            bands_json.push('\n');
        }
        bands_json.push_str("  ]");
        let manifest = format!(
            "{{\n  \"compiler\": \"gaia_dr3_stars_compiler\",\n  \"tap_sync\": \"{tap}\",\n  \"tap_async\": \"{}\",\n  \"table\": \"{TAP_FROM}\",\n  \"columns\": [{}],\n  \"selection\": {{\n    \"gaia_dr3_mag_band\": [{MAG_LO}, {MAG_HI}],\n    \"bright_source\": \"{hip_spec}\",\n    \"bright_mag_limit_v\": {HIP_BRIGHT_LIMIT},\n    \"adaptive_max_rows\": {max_rows},\n    \"record_stride_bytes\": {STAR_BIN_STRIDE},\n    \"record_epoch_yr\": 2016.0\n  }},\n  \"bands\": {bands_json},\n  \"gaia_rows\": {total_rows},\n  \"gaia_accepted\": {total_accepted},\n  \"gaia_skipped\": {total_skipped},\n  \"bright_hip_rows\": {},\n  \"bright_rv_matched\": {},\n  \"bright_accepted\": {bright_accepted},\n  \"bright_skipped\": {bright_skipped},\n  \"bright_sha256\": \"{bright_sha}\",\n  \"records\": {total},\n  \"bytes\": {},\n  \"trailing_record_withheld\": {withheld},\n  \"bin\": \"{out}\",\n  \"bin_sha256\": \"{sha}\"\n}}\n",
            tap_async_url(&tap),
            TAP_COLUMNS
                .iter()
                .map(|c| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(", "),
            hip_rows.len(),
            rv_map.len(),
            bytes.len()
        );
        match std::fs::File::create(&path).and_then(|mut f| f.write_all(manifest.as_bytes())) {
            Ok(()) => println!("manifest → {path}"),
            Err(err) => {
                eprintln!("write {path} returned void: {err}");
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_literals_keep_nine_decimals() {
        assert_eq!(mag_lit(1.94), "1.940000000");
        assert_eq!(mag_lit(11.5), "11.500000000");
    }

    #[test]
    fn star_record_layout_is_56_bytes_with_sigma_slots() {
        let rec = encode_star(
            10.0,
            -20.0,
            1.5,
            -2.5,
            3.0,
            5.0,
            0.8,
            12_000.0,
            Some(0.1),
            Some(0.2),
            Some(0.3),
        )
        .expect("a finite star encodes");
        assert_eq!(rec.len(), STAR_BIN_STRIDE);
        let ra = f64::from_le_bytes(rec[0..8].try_into().expect("8 bytes"));
        let dec = f64::from_le_bytes(rec[8..16].try_into().expect("8 bytes"));
        let plx = f32::from_le_bytes(rec[24..28].try_into().expect("4 bytes"));
        let color = f32::from_le_bytes(rec[36..40].try_into().expect("4 bytes"));
        let sig = f32::from_le_bytes(rec[52..56].try_into().expect("4 bytes"));
        assert_eq!(ra, 10.0);
        assert_eq!(dec, -20.0);
        assert_eq!(plx, 3.0);
        assert!((color - 0.8).abs() < 1e-6);
        assert_eq!(sig, 0.3);
    }

    #[test]
    fn absent_sigma_slot_is_zero_pad() {
        assert_eq!(sigma_slot(None), 0.0);
        assert_eq!(sigma_slot(Some(-1.0)), 0.0);
        assert_eq!(sigma_slot(Some(0.25)), 0.25);
    }
}
