use omegaflow::archivar::ephemeris::body_table;
use omegaflow::archivar::ephemeris_slice::{Slice, chain_position, slice_kernel};
use omegaflow::archivar::{C_LIGHT, J2000_EPOCH, fetch_raw, fetch_raw_bytes, load_sources};
use omegaflow::json::{JsonVal, parse_json};
use omegaflow::kbo::{FAM_CLASSICAL, KboRec, family_name, rec_from_row, state_at};
use omegaflow::te::{surrogate_stats_phase, transfer_entropy_lag};
use omegaflow::weberin::planetary_bodies;
use std::collections::HashMap;
use std::sync::Arc;

const PROBES: [&str; 3] = ["voyager1", "voyager2", "new_horizons"];
const GM_SUN: f64 = omegaflow::kepler::GM_SUN_M3_S2;
const AU_M: f64 = omegaflow::kepler::AU_M;
const DT_DAYS: f64 = 30.0;
const W_YR: f64 = 400.0;
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

struct Planet {
    name: String,
    gm: f64,
}

struct RawTable {
    jd: Vec<f64>,
    pos_m: Vec<[f64; 3]>,
}

impl RawTable {
    fn parse(text: &str) -> Option<Self> {
        let mut jd = Vec::new();
        let mut pos_m = Vec::new();
        let mut in_block = false;
        let mut current_jd: Option<f64> = None;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with("$$SOE") {
                in_block = true;
                continue;
            }
            if line.starts_with("$$EOE") {
                break;
            }
            if !in_block || line.is_empty() {
                continue;
            }
            if line.starts_with("VX=") || line.starts_with("LT=") {
                continue;
            }
            if let Some(eq_pos) = line.find('=')
                && let Ok(parsed) = line[..eq_pos].trim().parse::<f64>()
            {
                current_jd = Some(parsed);
            }
            let Some(t) = current_jd else {
                continue;
            };
            if !(line.contains("X =") && line.contains("Y =") && line.contains("Z =")) {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            let mut x = None;
            let mut y = None;
            let mut z = None;
            for (i, p) in parts.iter().enumerate() {
                let val = if *p == "X" || *p == "Y" || *p == "Z" {
                    if i + 1 < parts.len() && parts[i + 1].starts_with('=') {
                        let v = &parts[i + 1][1..];
                        if v.is_empty() && i + 2 < parts.len() {
                            parts[i + 2].parse::<f64>().ok()
                        } else {
                            v.parse::<f64>().ok()
                        }
                    } else if i + 2 < parts.len() && parts[i + 1] == "=" {
                        parts[i + 2].parse::<f64>().ok()
                    } else {
                        None
                    }
                } else {
                    None
                };
                match *p {
                    "X" => x = val,
                    "Y" => y = val,
                    "Z" => z = val,
                    _ => {}
                }
            }
            if let (Some(x), Some(y), Some(z)) = (x, y, z) {
                jd.push(t);
                pos_m.push([x * 1000.0, y * 1000.0, z * 1000.0]);
            }
        }
        if jd.len() < 2 {
            return None;
        }
        Some(Self { jd, pos_m })
    }

    fn span(&self) -> (f64, f64) {
        (self.jd[0], self.jd[self.jd.len() - 1])
    }

    fn position_m(&self, tdb: f64) -> Option<[f64; 3]> {
        let t = tdb / 86400.0 + J2000_EPOCH;
        let n = self.jd.len();
        if t < self.jd[0] || t > self.jd[n - 1] {
            return None;
        }
        let idx = self.jd.partition_point(|&x| x < t);
        if idx == 0 {
            return Some(self.pos_m[0]);
        }
        if idx >= n {
            return Some(self.pos_m[n - 1]);
        }
        let t0 = self.jd[idx - 1];
        let t1 = self.jd[idx];
        let frac = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
        let a = self.pos_m[idx - 1];
        let b = self.pos_m[idx];
        Some([
            a[0] + frac * (b[0] - a[0]),
            a[1] + frac * (b[1] - a[1]),
            a[2] + frac * (b[2] - a[2]),
        ])
    }
}

struct EphStore {
    slice_origins: Vec<(String, Arc<Vec<Slice>>, (f64, f64))>,
    slice_pos: HashMap<String, (usize, i32, (f64, f64))>,
    raw: HashMap<String, RawTable>,
    gms: HashMap<String, f64>,
}

impl EphStore {
    fn coverage(&self, name: &str) -> Option<(f64, f64)> {
        if let Some(table) = self.raw.get(name) {
            return Some(table.span());
        }
        self.slice_pos.get(name).map(|(_, _, span)| *span)
    }

    fn position(&self, name: &str, tdb: f64) -> Option<[f64; 3]> {
        if let Some(table) = self.raw.get(name) {
            return table.position_m(tdb);
        }
        let (origin, target, _) = self.slice_pos.get(name)?;
        let (_, slices, _) = self.slice_origins.get(*origin)?;
        chain_position(slices, *target, tdb).map(|p| [p[0] * 1000.0, p[1] * 1000.0, p[2] * 1000.0])
    }

    fn velocity(&self, name: &str, tdb: f64) -> Option<[f64; 3]> {
        let before = self.position(name, tdb - 1.0)?;
        let after = self.position(name, tdb + 1.0)?;
        Some([
            (after[0] - before[0]) / 2.0,
            (after[1] - before[1]) / 2.0,
            (after[2] - before[2]) / 2.0,
        ])
    }
}

fn ephemerides_text() -> Option<String> {
    for path in ["phi/ephemerides.tsv", "phi/ephemerides.\u{03c6}"] {
        if let Ok(text) = std::fs::read_to_string(path) {
            return Some(text);
        }
    }
    None
}

fn block_field<'a>(block: &'a str, key: &str) -> Option<&'a str> {
    block.lines().find_map(|l| {
        l.strip_prefix(key)
            .and_then(|r| r.split_whitespace().next())
    })
}

fn parse_span(text: &str) -> Option<(f64, f64)> {
    let (a, b) = text.split_once("..")?;
    let lo: f64 = a.trim().parse().ok()?;
    let hi: f64 = b.trim().parse().ok()?;
    (lo <= hi).then_some((lo, hi))
}

fn temp_kernel_path(url: &str) -> std::path::PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    std::env::temp_dir().join(format!(
        "omegaflow-kbo-{}-{:016x}.bsp",
        std::process::id(),
        h.finish()
    ))
}

fn load_gms(store: &mut EphStore, blocks: &[&str]) {
    let table = body_table();
    for block in blocks {
        if block_field(block, "body") != Some("gm_de440") {
            continue;
        }
        let url = block_field(block, "distribution").or_else(|| block_field(block, "origin"));
        let Some(url) = url else {
            eprintln!("gm kernel: body gm_de440 carries no origin or distribution URL");
            continue;
        };
        let Some(bytes) = fetch_raw_bytes(url) else {
            eprintln!("gm kernel: {url} fetch void");
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let parsed = omegaflow::pck::parse(Some(&text), None);
        for (id, body) in parsed {
            let Some(gm) = body.gm_m3_s2 else {
                continue;
            };
            let Some(info) = table.get(&id) else {
                continue;
            };
            store.gms.insert(info.name.clone(), gm);
        }
    }
}

fn load_ephemeris_slices(store: &mut EphStore, planets: &[String], probes: &[&str]) {
    let Some(text) = ephemerides_text() else {
        return;
    };
    let all_blocks: Vec<&str> = text
        .split("\n\n")
        .filter(|b| !b.trim().is_empty())
        .collect();
    let blocks: Vec<&str> = all_blocks
        .iter()
        .copied()
        .filter(|b| b.contains("format ephemeris_slice"))
        .collect();
    if blocks.is_empty() {
        return;
    }
    load_gms(store, &all_blocks);
    let table = body_table();
    let mut origins: Vec<String> = Vec::new();
    let mut spans: HashMap<String, (f64, f64)> = HashMap::new();
    for block in &blocks {
        let Some(origin) = block_field(block, "origin") else {
            continue;
        };
        let Some(span) = block_field(block, "coverage").and_then(parse_span) else {
            continue;
        };
        if !origins.iter().any(|o| o == origin) {
            origins.push(origin.to_string());
        }
        let e = spans.entry(origin.to_string()).or_insert(span);
        e.0 = e.0.min(span.0);
        e.1 = e.1.max(span.1);
    }

    for origin in &origins {
        if !origin.ends_with(".bsp") {
            eprintln!("ephemeris_slice: {origin}: origin is not a SPK kernel; slice not cut");
            continue;
        }
        let Some(bytes) = fetch_raw_bytes(origin) else {
            eprintln!("ephemeris_slice: {origin} fetch void");
            continue;
        };
        let path = temp_kernel_path(origin);
        if let Err(e) = std::fs::write(&path, &bytes) {
            eprintln!("ephemeris_slice: {} write void: {e}", path.display());
            continue;
        }
        let cut = slice_kernel(&path.to_string_lossy());
        let _ = std::fs::remove_file(&path);
        let (slices, unsupported) = match cut {
            Ok(v) => v,
            Err(e) => {
                eprintln!("ephemeris_slice: {origin} slice failed: {e}");
                continue;
            }
        };
        if slices.is_empty() {
            eprintln!("ephemeris_slice: {origin} carries no type 2/3 segment");
            continue;
        }
        let span = spans
            .get(origin)
            .copied()
            .unwrap_or((J2000_EPOCH, J2000_EPOCH + 1.0));
        let idx = store.slice_origins.len();
        store
            .slice_origins
            .push((origin.clone(), Arc::new(slices), span));
        eprintln!(
            "ephemeris_slice: {origin}: {} segments ({unsupported} types not copied)",
            store.slice_origins[idx].1.len()
        );

        for block in blocks
            .iter()
            .filter(|b| block_field(b, "origin") == Some(origin.as_str()))
        {
            let Some(body_line) = block.lines().find_map(|l| l.strip_prefix("body ")) else {
                continue;
            };
            let Some(target) = body_line
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<i32>().ok())
            else {
                continue;
            };
            let Some(canonical) = table.get(&target).map(|b| b.name.clone()) else {
                continue;
            };
            let wanted = planets.iter().any(|p| p == &canonical)
                || probes.iter().any(|p| p == &canonical)
                || body_line.split_whitespace().next() == Some(canonical.as_str());
            if wanted {
                store
                    .slice_pos
                    .entry(canonical)
                    .or_insert((idx, target, span));
            }
        }
    }

    for planet in planets {
        if store.slice_pos.contains_key(planet) || store.raw.contains_key(planet) {
            continue;
        }
        let ids: Vec<i32> = table
            .iter()
            .filter(|(_, b)| &b.name == planet)
            .map(|(id, _)| *id)
            .collect();
        'origins: for (idx, (_, slices, span)) in store.slice_origins.iter().enumerate() {
            let et0 = (span.0 - J2000_EPOCH) * 86400.0;
            let et1 = (span.1 - J2000_EPOCH) * 86400.0;
            let e = (et0 + et1) / 2.0;
            for target in &ids {
                if chain_position(slices, *target, e).is_some() {
                    store
                        .slice_pos
                        .insert(planet.clone(), (idx, *target, *span));
                    break 'origins;
                }
            }
        }
    }
}

fn acc(r: [f64; 3], tdb: f64, planets: &[Planet], eph: &EphStore) -> Option<[f64; 3]> {
    let r2 = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
    let r3 = r2 * r2.sqrt();
    let mut a = [
        -GM_SUN * r[0] / r3,
        -GM_SUN * r[1] / r3,
        -GM_SUN * r[2] / r3,
    ];
    for p in planets {
        let q = eph.position(&p.name, tdb)?;
        let dx = q[0] - r[0];
        let dy = q[1] - r[1];
        let dz = q[2] - r[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        let d3 = d2 * d2.sqrt();
        if d3 <= 0.0 {
            continue;
        }
        a[0] += p.gm * dx / d3;
        a[1] += p.gm * dy / d3;
        a[2] += p.gm * dz / d3;
    }
    Some(a)
}

fn elements_from_state(r: [f64; 3], v: [f64; 3]) -> (f64, f64, f64) {
    let h = [
        r[1] * v[2] - r[2] * v[1],
        r[2] * v[0] - r[0] * v[2],
        r[0] * v[1] - r[1] * v[0],
    ];
    let hh = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
    if hh <= 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let inc = (h[2] / hh).clamp(-1.0, 1.0).acos();
    let rn = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
    if rn <= 0.0 {
        return (inc, 0.0, 0.0);
    }
    let vh = [
        v[1] * h[2] - v[2] * h[1],
        v[2] * h[0] - v[0] * h[2],
        v[0] * h[1] - v[1] * h[0],
    ];
    let ev = [
        vh[0] / GM_SUN - r[0] / rn,
        vh[1] / GM_SUN - r[1] / rn,
        vh[2] / GM_SUN - r[2] / rn,
    ];
    let e = (ev[0] * ev[0] + ev[1] * ev[1] + ev[2] * ev[2]).sqrt();
    let nx = -h[1];
    let ny = h[0];
    let nn = (nx * nx + ny * ny).sqrt();
    if nn < 1e-12 || e < 1e-12 {
        return (inc, e, 0.0);
    }
    let node = ny.atan2(nx);
    let cos_w = (nx * ev[0] + ny * ev[1]) / (nn * e);
    let w = if ev[2] >= 0.0 {
        cos_w.clamp(-1.0, 1.0).acos()
    } else {
        -cos_w.clamp(-1.0, 1.0).acos()
    };
    (inc, e, node + w)
}

fn series_of(
    rec: &KboRec,
    planets: &[Planet],
    eph: &EphStore,
    dt_d: f64,
    samples: usize,
) -> Option<(Vec<f32>, Vec<f32>, f64)> {
    let t_lo = rec.epoch_jd - W_YR * 365.25;
    let t_hi = rec.epoch_jd + W_YR * 365.25;
    for p in planets {
        let (lo, hi) = eph.coverage(&p.name)?;
        if t_lo < lo || t_hi > hi {
            return None;
        }
    }
    let (r0, v0) = state_at(rec, rec.epoch_jd)?;
    let steps = ((2.0 * W_YR * 365.25) / dt_d) as usize;
    if steps < 2 * samples {
        return None;
    }
    let stride = steps / samples;
    let tdb0 = (rec.epoch_jd - J2000_EPOCH) * 86400.0;
    let dt = dt_d * 86400.0;
    let mut r = r0;
    let mut v = v0;
    let a0 = acc(r, tdb0, planets, eph)?;
    v = [
        v[0] + 0.5 * dt * a0[0],
        v[1] + 0.5 * dt * a0[1],
        v[2] + 0.5 * dt * a0[2],
    ];
    let mut rs = Vec::with_capacity(samples);
    let mut ws = Vec::with_capacity(samples);
    let mut prev_w = 0.0;
    for k in 1..=steps {
        let tdb = tdb0 + k as f64 * dt;
        r = [r[0] + dt * v[0], r[1] + dt * v[1], r[2] + dt * v[2]];
        let a = acc(r, tdb, planets, eph)?;
        v = [v[0] + dt * a[0], v[1] + dt * a[1], v[2] + dt * a[2]];
        if k % stride == 0 && rs.len() < samples {
            let t_jd = rec.epoch_jd + k as f64 * dt_d;
            let (kr, _) = state_at(rec, t_jd)?;
            let dx = (r[0] - kr[0]) / AU_M;
            let dy = (r[1] - kr[1]) / AU_M;
            let dz = (r[2] - kr[2]) / AU_M;
            let (_, _, mut w) = elements_from_state(r, v);
            let mut d = w - prev_w;
            while d > std::f64::consts::PI {
                w -= std::f64::consts::TAU;
                d -= std::f64::consts::TAU;
            }
            while d < -std::f64::consts::PI {
                w += std::f64::consts::TAU;
                d += std::f64::consts::TAU;
            }
            prev_w = w;
            rs.push((dx * dx + dy * dy + dz * dz).sqrt() as f32);
            ws.push(w as f32);
        }
    }
    let max_r = rs.iter().copied().fold(0.0f32, f32::max);
    Some((rs, ws, max_r as f64))
}

fn load_kbo_asset(bin: &str) -> Vec<KboRec> {
    let (text, source_name) = if std::path::Path::new(bin).exists() {
        (std::fs::read_to_string(bin).ok(), bin.to_string())
    } else {
        let sources = load_sources();
        let block = sources.iter().find(|s| s.url.contains("kbo_elements.json"));
        match block {
            Some(s) => (
                fetch_raw(&s.url, None, &[]),
                format!("sources.tsv {}", s.url),
            ),
            None => (None, "block pending (nicht_gemessen)".to_string()),
        }
    };
    let Some(text) = text else {
        eprintln!("kbo catalog: fetch void ({source_name})");
        return Vec::new();
    };
    let Some(root) = parse_json(&text) else {
        eprintln!("kbo catalog: json void ({source_name})");
        return Vec::new();
    };
    let JsonVal::Obj(m) = &root else {
        eprintln!("kbo catalog: shape void");
        return Vec::new();
    };
    let Some(JsonVal::Arr(rows)) = m.get("data") else {
        eprintln!("kbo catalog: data void");
        return Vec::new();
    };
    let recs: Vec<KboRec> = rows.iter().filter_map(rec_from_row).collect();
    let n = recs.len();
    eprintln!("kbo catalog: {source_name} — {n} objects");
    recs
}

fn probe_series(
    name: &str,
    planets: &[Planet],
    eph: &EphStore,
    dt_d: f64,
    samples: usize,
) -> Option<(Vec<f32>, Vec<f32>, f64, f64)> {
    let (lo, hi) = eph.coverage(name)?;
    let window_days = hi - lo;
    for p in planets {
        let (plo, phi) = eph.coverage(&p.name)?;
        if lo < plo || hi > phi {
            return None;
        }
    }
    let tdb_lo = (lo - J2000_EPOCH) * 86400.0;
    let r0 = eph.position(name, tdb_lo)?;
    let v0 = eph.velocity(name, tdb_lo)?;
    let steps = (window_days / dt_d) as usize;
    if steps < 64 {
        return None;
    }
    let s_eff = samples.min(steps / 2);
    let stride = steps / s_eff;
    let dt = dt_d * 86400.0;
    let mut r = r0;
    let mut v = v0;
    let a0 = acc(r, tdb_lo, planets, eph)?;
    v = [
        v[0] + 0.5 * dt * a0[0],
        v[1] + 0.5 * dt * a0[1],
        v[2] + 0.5 * dt * a0[2],
    ];
    let mut rs = Vec::with_capacity(s_eff);
    let mut ws = Vec::with_capacity(s_eff);
    let mut prev_w = 0.0;
    for k in 1..=steps {
        let tdb = tdb_lo + k as f64 * dt;
        r = [r[0] + dt * v[0], r[1] + dt * v[1], r[2] + dt * v[2]];
        let a = acc(r, tdb, planets, eph)?;
        v = [v[0] + dt * a[0], v[1] + dt * a[1], v[2] + dt * a[2]];
        if k % stride == 0 && rs.len() < s_eff {
            let t_jd = lo + k as f64 * dt_d;
            let tdb = (t_jd - J2000_EPOCH) * 86400.0;
            let geerntet = eph.position(name, tdb)?;
            let dx = (r[0] - geerntet[0]) / AU_M;
            let dy = (r[1] - geerntet[1]) / AU_M;
            let dz = (r[2] - geerntet[2]) / AU_M;
            let (_, _, mut w) = elements_from_state(r, v);
            let mut d = w - prev_w;
            while d > std::f64::consts::PI {
                w -= std::f64::consts::TAU;
                d -= std::f64::consts::TAU;
            }
            while d < -std::f64::consts::PI {
                w += std::f64::consts::TAU;
                d += std::f64::consts::TAU;
            }
            prev_w = w;
            rs.push((dx * dx + dy * dy + dz * dz).sqrt() as f32);
            ws.push(w as f32);
        }
    }
    let max_r = rs.iter().copied().fold(0.0f32, f32::max);
    Some((rs, ws, max_r as f64, window_days))
}

fn sweep_te(rs: &[f32], ws: &[f32], lag_max: usize) -> (f64, usize, &'static str) {
    let mut best_te = 0.0f64;
    let mut best_lag = 0usize;
    for lag in 0..=lag_max {
        if let Some(te) = transfer_entropy_lag(rs, ws, lag)
            && te > best_te
        {
            best_te = te;
            best_lag = lag;
        }
    }
    let mut rev_te = 0.0f64;
    let mut rev_lag = 0usize;
    for lag in 0..=lag_max {
        if let Some(te) = transfer_entropy_lag(ws, rs, lag)
            && te > rev_te
        {
            rev_te = te;
            rev_lag = lag;
        }
    }
    if best_te >= rev_te {
        (best_te, best_lag, "R->ϖ")
    } else {
        (rev_te, rev_lag, "ϖ->R")
    }
}

fn lag_distance_au(lag: usize, sample_days: f64) -> f64 {
    lag as f64 * sample_days * 86400.0 * C_LIGHT / AU_M
}

fn rayleigh_r(vars: &[f64]) -> (f64, f64) {
    if vars.is_empty() {
        return (0.0, 0.0);
    }
    let n = vars.len() as f64;
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    for &v in vars {
        sx += v.cos();
        sy += v.sin();
    }
    let r = (sx * sx + sy * sy).sqrt() / n;
    (r, sy.atan2(sx).to_degrees().rem_euclid(360.0))
}

fn uniform_null_r(n: usize, seed: u64, n_rep: usize) -> (f64, f64) {
    let mut rng = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut vals = Vec::with_capacity(n_rep);
    for _ in 0..n_rep {
        let mut sx = 0.0f64;
        let mut sy = 0.0f64;
        for _ in 0..n {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let u = (rng >> 11) as f64 / (1u64 << 53) as f64;
            let ang = u * std::f64::consts::TAU;
            sx += ang.cos();
            sy += ang.sin();
        }
        vals.push((sx * sx + sy * sy).sqrt() / n as f64);
    }
    let m = vals.len() as f64;
    let mean = vals.iter().sum::<f64>() / m;
    let var = vals.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / m;
    (mean, mean + 2.0 * var.sqrt())
}

fn family_verdict(
    label: &str,
    n: usize,
    rs: &[f32],
    ws: &[f32],
    lag_max: usize,
    fam: f64,
) -> (f64, usize, Option<f64>) {
    if n < 30 {
        println!("{label:<22} n {n:<5} no statement (n < 30)");
        return (0.0, 0, None);
    }
    let mut best_te = 0.0f64;
    let mut best_lag = 0usize;
    for lag in 0..=lag_max {
        if let Some(te) = transfer_entropy_lag(rs, ws, lag)
            && te > best_te
        {
            best_te = te;
            best_lag = lag;
        }
    }
    let mut rev_te = 0.0f64;
    let mut rev_lag = 0usize;
    for lag in 0..=lag_max {
        if let Some(te) = transfer_entropy_lag(ws, rs, lag)
            && te > rev_te
        {
            rev_te = te;
            rev_lag = lag;
        }
    }
    let (forward, dir) = if best_te >= rev_te {
        (best_te, "R->ϖ")
    } else {
        (rev_te, "ϖ->R")
    };
    let lag = if best_te >= rev_te { best_lag } else { rev_lag };
    let thr = surrogate_stats_phase(rs, ws, lag, SEED).map(|(_, _, t)| t);
    let word = if forward > fam {
        "fam-carrying"
    } else if matches!(thr, Some(t) if forward > t) {
        "arrow above own threshold, below family threshold"
    } else if thr.is_some() {
        "still"
    } else {
        "surrogate threshold pending (nicht_gemessen) — no verdict"
    };
    match thr {
        Some(thr) => println!(
            "{label:<22} n {n:<5} te {forward:.4e} ({dir}, lag {lag}) thr {thr:.4e} fam {fam:.4e} | {word}"
        ),
        None => println!(
            "{label:<22} n {n:<5} te {forward:.4e} ({dir}, lag {lag}) thr pending (nicht_gemessen) fam {fam:.4e} | {word}"
        ),
    }
    (forward, lag, thr)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut bin = "kbo_elements.json".to_string();
    let mut limit = usize::MAX;
    let mut family_filter: Option<u8> = None;
    let mut lag_max = 64usize;
    let mut samples = 256usize;
    let mut dt_d = DT_DAYS;
    let mut check_only = false;
    let mut cluster_only = false;
    let mut probe_paths: HashMap<String, String> = HashMap::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--bin" => {
                i += 1;
                bin = args.get(i).cloned().unwrap_or(bin);
            }
            "--limit" => {
                i += 1;
                limit = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(limit);
            }
            "--family" => {
                i += 1;
                family_filter = args.get(i).and_then(|s| s.parse().ok());
            }
            "--lag-max" => {
                i += 1;
                lag_max = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(lag_max);
            }
            "--samples" => {
                i += 1;
                samples = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(samples);
            }
            "--dt-d" => {
                i += 1;
                dt_d = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(dt_d);
            }
            "--probe-voyager1" | "--probe-voyager2" | "--probe-new-horizons" => {
                let key = args[i].trim_start_matches("--probe-").to_string();
                i += 1;
                if let Some(path) = args.get(i) {
                    probe_paths.insert(key, path.clone());
                }
            }
            "--cluster-only" => cluster_only = true,
            "--check-bins" => check_only = true,
            _ => {
                eprintln!(
                    "usage: kbo_residue_probe [--bin <f>] [--limit N] [--family F] [--lag-max M] [--samples S] [--dt-d D] [--probe-<name> <raw-Horizons-vectors>] [--check-bins]"
                );
                return;
            }
        }
        i += 1;
    }

    let planet_bodies = planetary_bodies();
    let mut eph = EphStore {
        slice_origins: Vec::new(),
        slice_pos: HashMap::new(),
        raw: HashMap::new(),
        gms: HashMap::new(),
    };
    let mut planets: Vec<Planet> = Vec::new();
    load_ephemeris_slices(&mut eph, &planet_bodies, &PROBES);
    for name in &planet_bodies {
        if planets.iter().any(|p| &p.name == name) {
            continue;
        }
        let gm = eph.gms.get(name).copied();
        let span = eph.coverage(name);
        match (gm, span) {
            (Some(gm), Some((lo, hi))) if gm.is_finite() && gm > 0.0 => {
                eprintln!("{name:<9} gm {gm:.6e} span {lo:.2}..{hi:.2}");
                planets.push(Planet {
                    name: name.clone(),
                    gm,
                });
            }
            (_, None) => {}
            (None, Some(_)) => {
                eprintln!(
                    "{name}: gm pending (nicht_gemessen) from gm_de440 — the body does not carry the mass"
                )
            }
            (Some(_), Some(_)) => {
                eprintln!("{name}: gm is not a finite positive mass — body skipped")
            }
        }
    }
    if check_only {
        return;
    }
    if planets.len() < planet_bodies.len() {
        eprintln!(
            "model incomplete: {} of {} planets",
            planets.len(),
            planet_bodies.len()
        );
        if planets.is_empty() {
            return;
        }
    }

    let recs = load_kbo_asset(&bin);
    let sel: Vec<KboRec> = recs
        .into_iter()
        .filter(|r| family_filter.map(|f| r.family == f).unwrap_or(true))
        .take(limit)
        .collect();
    eprintln!("objects: {} selected", sel.len());
    if sel.is_empty() {
        return;
    }

    if cluster_only {
        println!("=== The direct test: ϖ-clustering of the harvested orbits (Rayleigh) ===");
        println!(
            "Null: Rayleigh null from uniformly distributed angles (1000 realizations, mean+2σ — the permutation is not suited here, R is order-invariant). This is the science test (Batygin & Brown 2016) on the harvested orbits — without bias correction (those carry Shankman/Bernardinelli/Napier)."
        );
        for f in 0u8..=9 {
            let vars: Vec<f64> = sel
                .iter()
                .filter(|r| r.family == f)
                .map(|r| (r.node_deg + r.peri_deg).to_radians())
                .collect();
            let n = vars.len();
            if n < 30 {
                println!("{:<10} n {n:<6} no statement (n < 30)", family_name(f));
                continue;
            }
            let (r, mean) = rayleigh_r(&vars);
            let (null_mean, thr) = uniform_null_r(n, SEED, 1000);
            let word = if r > thr { "clustered" } else { "still" };
            println!(
                "{:<10} n {n:<6} R {r:.4} ϖ̄ {mean:6.1}° null {null_mean:.4} thr {thr:.4} | {word}",
                family_name(f)
            );
        }
        let etno: Vec<f64> = sel
            .iter()
            .filter(|r| r.a_au >= 250.0 && r.a_au * (1.0 - r.e) >= 30.0)
            .map(|r| (r.node_deg + r.peri_deg).to_radians())
            .collect();
        let etno_n = etno.len();
        let (etno_r, etno_mean) = rayleigh_r(&etno);
        if etno_n < 30 {
            println!("{:<10} n {etno_n:<6} no statement (n < 30)", "etno q>30");
        } else {
            let (null_mean, thr) = uniform_null_r(etno_n, SEED, 1000);
            let word = if etno_r > thr { "clustered" } else { "still" };
            println!(
                "{:<10} n {etno_n:<6} R {etno_r:.4} ϖ̄ {etno_mean:6.1}° null {null_mean:.4} thr {thr:.4} | {word}",
                "etno q>30"
            );
        }
        let tdb_now = (2461200.5 - J2000_EPOCH) * 86400.0;
        let mut planet_vars: Vec<f64> = Vec::new();
        for p in &planets {
            if let (Some(pos), Some(vel)) = (
                eph.position(&p.name, tdb_now),
                eph.velocity(&p.name, tdb_now),
            ) {
                let (_, _, w) = elements_from_state(pos, vel);
                planet_vars.push(w);
            }
        }
        let (pr, pmean) = rayleigh_r(&planet_vars);
        println!(
            "planets  n {:<6} R {pr:.4} ϖ̄ {pmean:6.1}°",
            planet_vars.len()
        );
        if etno_n >= 30 {
            let diff = (etno_mean - pmean).rem_euclid(360.0);
            let ang = if diff > 180.0 { 360.0 - diff } else { diff };
            println!("anti-alignment: |ϖ̄_etno − ϖ̄_planets| = {ang:.1}° (P9 expects ~180°)");
        }
        return;
    }

    println!("=== Nadel VI: TE(residue -> orbit) per family + probes ===");
    println!(
        "Construction: R(t) = |Kepler(orbit_harvested) - N-body(Sun+8, Leapfrog dt {dt_d} d)| in AU; orbit = ϖ(t) from the N-body run; {samples} samples per object, window ±{W_YR} yr (coverage bound of the ephemeris bins); mean series per family."
    );
    println!(
        "Probes: orbit_harvested = the Horizons long window (tracking reconstruction, 32-d grid, cruise from 1981/1989/2007 — the flybys stay out, Nadel II); model = Sun+8 from window start; R = |measured - model|. Lag -> location via the c travel time (signal_reach law of the Archivar: d = lag × sample days × c)."
    );
    println!(
        "Null controls: I Sun-only self-run (R must ≈ 0), II cold Classicals (e<0.15, i<5 deg), III phase-randomized surrogate threshold (mean+2σ, f64 FFT); fam = max surrogate threshold of the round."
    );

    let mut fam_rs: HashMap<u8, Vec<f64>> = HashMap::new();
    let mut fam_ws: HashMap<u8, Vec<f64>> = HashMap::new();
    let mut fam_n: HashMap<u8, usize> = HashMap::new();
    let mut fam_rstat: HashMap<u8, (f64, f64)> = HashMap::new();
    let mut cold_rs: Vec<f64> = vec![0.0; samples];
    let mut cold_ws: Vec<f64> = vec![0.0; samples];
    let mut cold_n = 0usize;
    let mut model_gaps = 0usize;

    for rec in &sel {
        let Some((rs, ws, max_r)) = series_of(rec, &planets, &eph, dt_d, samples) else {
            model_gaps += 1;
            continue;
        };
        let n = *fam_n.entry(rec.family).or_insert(0);
        if n == 0 {
            fam_rs.insert(rec.family, vec![0.0; samples]);
            fam_ws.insert(rec.family, vec![0.0; samples]);
        }
        for k in 0..samples {
            fam_rs.get_mut(&rec.family).unwrap()[k] += rs[k] as f64;
            fam_ws.get_mut(&rec.family).unwrap()[k] += ws[k] as f64;
        }
        fam_n.insert(rec.family, n + 1);
        let st = fam_rstat.entry(rec.family).or_insert((0.0, 0.0));
        st.0 += max_r;
        st.1 = st.1.max(max_r);
        if rec.family == FAM_CLASSICAL && rec.e < 0.15 && rec.incl_deg < 5.0 {
            for k in 0..samples {
                cold_rs[k] += rs[k] as f64;
                cold_ws[k] += ws[k] as f64;
            }
            cold_n += 1;
        }
    }

    let mut probes_out: Vec<(String, Vec<f32>, Vec<f32>, f64, f64)> = Vec::new();
    for name in ["voyager1", "voyager2", "new_horizons"] {
        let long = format!("{name}_long");
        let Some(path) = probe_paths.get(name) else {
            println!(
                "probe {name:<12} raw Horizons vectors pending (nicht_gemessen) (--probe-{name} <file>) — pending"
            );
            continue;
        };
        let Some(text) = std::fs::read_to_string(path).ok() else {
            println!("probe {name:<12} raw Horizons vectors read void ({path}) — pending");
            continue;
        };
        let Some(table) = RawTable::parse(&text) else {
            println!("probe {name:<12} raw Horizons vectors parse void ({path}) — pending");
            continue;
        };
        let (lo, hi) = table.span();
        eprintln!(
            "{long:<18} raw Horizons vectors: {} samples, span {lo:.2}..{hi:.2} (linear between raw samples)",
            table.jd.len()
        );
        eph.raw.insert(long.clone(), table);
        println!(
            "probe {name:<12} raw Horizons vectors: linear interpolation between the raw 2 d samples (no fit)"
        );
        match probe_series(&long, &planets, &eph, dt_d, samples) {
            Some((rs, ws, max_r, window_days)) => {
                probes_out.push((name.to_string(), rs, ws, max_r, window_days))
            }
            None => println!("probe {name:<12} series void — coverage or window too short"),
        }
    }

    let mut fams: Vec<u8> = fam_n.keys().copied().collect();
    fams.sort();
    let family_sample_days = (2.0 * W_YR * 365.25) / samples as f64;
    let mut fam = 0.0f64;
    let mut fam_update = |rs: &[f32], ws: &[f32]| {
        for lag in 0..=lag_max {
            for (x, y) in [(rs, ws), (ws, rs)] {
                if let Some((_, _, thr)) = surrogate_stats_phase(x, y, lag, SEED) {
                    fam = fam.max(thr);
                }
            }
        }
    };
    for f in &fams {
        let n = fam_n[f];
        let f_rs: Vec<f32> = fam_rs[f].iter().map(|&v| (v / n as f64) as f32).collect();
        let f_ws: Vec<f32> = fam_ws[f].iter().map(|&v| (v / n as f64) as f32).collect();
        fam_update(&f_rs, &f_ws);
    }
    for (_, rs, ws, _, _) in &probes_out {
        fam_update(rs, ws);
    }
    let (cold_rs_f, cold_ws_f): (Vec<f32>, Vec<f32>) = if cold_n >= 30 {
        (
            cold_rs
                .iter()
                .map(|&v| (v / cold_n as f64) as f32)
                .collect(),
            cold_ws
                .iter()
                .map(|&v| (v / cold_n as f64) as f32)
                .collect(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    if cold_n >= 30 {
        fam_update(&cold_rs_f, &cold_ws_f);
    }

    for f in &fams {
        let n = fam_n[f];
        if n < 30 {
            family_verdict(family_name(*f), n, &[], &[], lag_max, fam);
            continue;
        }
        let f_rs: Vec<f32> = fam_rs[f].iter().map(|&v| (v / n as f64) as f32).collect();
        let f_ws: Vec<f32> = fam_ws[f].iter().map(|&v| (v / n as f64) as f32).collect();
        let st = fam_rstat[f];
        let mean_r = st.0 / n as f64;
        let (te, lag, _) = family_verdict(family_name(*f), n, &f_rs, &f_ws, lag_max, fam);
        println!(
            "  residual |R| mean {mean_r:.4e} AU, max per object {:.4e} AU, te {te:.4e} @ lag {lag}, location at c travel time {:.1} AU",
            st.1,
            lag_distance_au(lag, family_sample_days)
        );
    }

    for (name, rs, ws, max_r, window_days) in &probes_out {
        let (te, lag, dir) = sweep_te(rs, ws, lag_max);
        let thr = match surrogate_stats_phase(rs, ws, lag, SEED) {
            Some((_, _, t)) => t,
            None => {
                println!(
                    "probe {name:<12} te {te:.4e} ({dir}, lag {lag}) thr pending (nicht_gemessen) — surrogate null not computable"
                );
                continue;
            }
        };
        let word = if te > fam {
            "fam-carrying"
        } else if te > thr {
            "arrow above own threshold, below family threshold"
        } else {
            "still"
        };
        let sample_days = window_days / rs.len() as f64;
        println!(
            "probe {name:<12} te {te:.4e} ({dir}, lag {lag}) thr {thr:.4e} fam {fam:.4e} | {word}"
        );
        println!(
            "  window {window_days:.0} d ({sample_days:.1} d/Sample), max R {max_r:.4e} AU, location at c travel time {:.1} AU",
            lag_distance_au(lag, sample_days)
        );
    }

    if cold_n >= 30 {
        family_verdict(
            "Null control II cold",
            cold_n,
            &cold_rs_f,
            &cold_ws_f,
            lag_max,
            fam,
        );
    } else {
        println!("Null control II cold n {cold_n} no statement (n < 30)");
    }

    if let Some(first) = sel.first() {
        let empty_planets: Vec<Planet> = Vec::new();
        let (_, _, max0) = match series_of(first, &empty_planets, &eph, dt_d, samples) {
            Some(s) => s,
            None => (Vec::new(), Vec::new(), f64::NAN),
        };
        println!(
            "Null control I Sun-only self-run ({}): max R {:.3e} AU — the integrator against the Kepler reference",
            family_name(first.family),
            max0
        );
    }
    eprintln!(
        "model gaps (series void): {model_gaps} of {} — Chebyshev coverage or 0-Kanon jump",
        sel.len()
    );
}
