use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::env;
use std::io::Cursor;

use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::inflate::gunzip_stream;

const MAS_PER_RAD: f64 = 206_264_806.247_096_36;
const ICRF3_SX_URL: &str = "https://hpiers.obspm.fr/icrs-pc/icrf/icrf3sx.txt";
const ICRF3_K_URL: &str = "https://hpiers.obspm.fr/icrs-pc/icrf/icrf3k.txt";
const ICRF3_XKA_URL: &str = "https://hpiers.obspm.fr/icrs-pc/icrf/icrf3xka.txt";
const GCRF3XM_URL: &str = "https://vizier.cfa.harvard.edu/ftp/cats/I/355/gcrf3xm.dat.gz";
const GAIA_TAP_URL: &str = "https://gea.esac.esa.int/tap-server/tap/sync";

fn percent_encode(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[derive(Clone, Debug)]
struct Source {
    name: String,
    iers: String,
    defining: bool,
    ra_deg: f64,
    dec_deg: f64,
    e_ra_s: f64,
    e_dec_arcsec: f64,
    corr: f64,
    mean_mjd: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct GaiaPm {
    pm_ra_mas_yr: f64,
    pm_dec_mas_yr: f64,
    ref_epoch_year: f64,
}

fn radio_year_from_mjd(mjd: f64) -> f64 {
    2000.0 + (mjd - 51_544.5) / 365.25
}

fn shifted_position(src: &Source, pm: &GaiaPm, target_mjd: f64) -> Option<Source> {
    let target_year = radio_year_from_mjd(target_mjd);
    let dt = target_year - pm.ref_epoch_year;
    let dec = src.dec_deg.to_radians();
    let cos_dec = dec.cos();
    if !(dt.is_finite() && cos_dec.abs() > 1e-6) {
        return None;
    }
    let ra_deg = src.ra_deg + pm.pm_ra_mas_yr * dt / 3.6e6 / cos_dec;
    let dec_deg = src.dec_deg + pm.pm_dec_mas_yr * dt / 3.6e6;
    if !(ra_deg.is_finite() && dec_deg.is_finite()) {
        return None;
    }
    Some(Source {
        ra_deg,
        dec_deg,
        ..src.clone()
    })
}

#[derive(Clone, Copy, Debug)]
struct Sep {
    dra: f64,
    ddec: f64,
    cxx: f64,
    cyy: f64,
    cxy: f64,
}

impl Sep {
    fn sigma(self) -> f64 {
        let det = self.cxx * self.cyy - self.cxy * self.cxy;
        if !(det > 0.0) {
            return f64::NAN;
        }
        let chi2 = (self.cyy * self.dra * self.dra - 2.0 * self.cxy * self.dra * self.ddec
            + self.cxx * self.ddec * self.ddec)
            / det;
        chi2.max(0.0).sqrt()
    }

    fn sep_mas(self) -> f64 {
        self.dra.hypot(self.ddec) * MAS_PER_RAD
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Rot {
    omega_mas: [f64; 3],
    sigma_mas: [f64; 3],
    chi2_dof: f64,
    n: usize,
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn declared_count(text: &str) -> Option<usize> {
    let first = text.lines().next()?;
    let token = first
        .split_whitespace()
        .find(|t| t.chars().all(|c| c.is_ascii_digit()))?;
    token.parse().ok()
}

fn parse_icrf(text: &str) -> Vec<Source> {
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.starts_with("ICRF J") {
            continue;
        }
        let t: Vec<&str> = line.split_whitespace().collect();
        if t.len() < 15 {
            continue;
        }
        let mut i = 3;
        let defining = t.get(i) == Some(&"D");
        if defining {
            i += 1;
        }
        let Ok(h) = t[i].parse::<f64>() else {
            continue;
        };
        let Ok(m) = t[i + 1].parse::<f64>() else {
            continue;
        };
        let Ok(s) = t[i + 2].parse::<f64>() else {
            continue;
        };
        i += 3;
        let dec_deg_token = t[i];
        let dec_sign = if dec_deg_token.starts_with('-') {
            -1.0
        } else {
            1.0
        };
        let Ok(dd) = dec_deg_token.parse::<f64>() else {
            continue;
        };
        let Ok(dm) = t[i + 1].parse::<f64>() else {
            continue;
        };
        let Ok(ds) = t[i + 2].parse::<f64>() else {
            continue;
        };
        i += 3;
        let Ok(e_ra_s) = t[i].parse::<f64>() else {
            continue;
        };
        let Ok(e_dec_arcsec) = t[i + 1].parse::<f64>() else {
            continue;
        };
        let Some(corr) = t.get(i + 2).and_then(|v| v.parse::<f64>().ok()) else {
            continue;
        };
        let mean_mjd = t.get(i + 3).and_then(|v| v.parse::<f64>().ok());
        if !(h.is_finite()
            && m.is_finite()
            && s.is_finite()
            && dd.is_finite()
            && e_ra_s.is_finite()
            && e_dec_arcsec.is_finite())
        {
            continue;
        }
        out.push(Source {
            name: t[1].to_string(),
            iers: t[2].to_string(),
            defining,
            ra_deg: (h + m / 60.0 + s / 3600.0) * 15.0,
            dec_deg: (dd.abs() + dm / 60.0 + ds / 3600.0) * dec_sign,
            e_ra_s,
            e_dec_arcsec,
            corr,
            mean_mjd,
        });
    }
    out
}

fn by_name(v: Vec<Source>) -> BTreeMap<String, Source> {
    v.into_iter().map(|s| (s.name.clone(), s)).collect()
}

fn sep(a: &Source, b: &Source) -> Sep {
    let dec_mid = ((a.dec_deg + b.dec_deg) * 0.5).to_radians();
    let dra = ((a.ra_deg - b.ra_deg).to_radians()) * dec_mid.cos();
    let ddec = (a.dec_deg - b.dec_deg).to_radians();
    let ax = a.e_ra_s * 15.0 * dec_mid.cos() / 3600.0 * (std::f64::consts::PI / 180.0);
    let ay = a.e_dec_arcsec / 3600.0 * (std::f64::consts::PI / 180.0);
    let bx = b.e_ra_s * 15.0 * dec_mid.cos() / 3600.0 * (std::f64::consts::PI / 180.0);
    let by = b.e_dec_arcsec / 3600.0 * (std::f64::consts::PI / 180.0);
    Sep {
        dra,
        ddec,
        cxx: ax * ax + bx * bx,
        cyy: ay * ay + by * by,
        cxy: a.corr * ax * ay + b.corr * bx * by,
    }
}

fn pct(part: usize, n: usize) -> f64 {
    if n == 0 {
        f64::NAN
    } else {
        100.0 * part as f64 / n as f64
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len();
    if n == 0 {
        return f64::NAN;
    }
    if n % 2 == 1 {
        values[n / 2]
    } else {
        0.5 * (values[n / 2 - 1] + values[n / 2])
    }
}

fn cross(u: [f64; 3], v: [f64; 3]) -> [f64; 3] {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn unit(ra_rad: f64, dec_rad: f64) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let (sa, ca) = ra_rad.sin_cos();
    let (sd, cd) = dec_rad.sin_cos();
    let r = [cd * ca, cd * sa, sd];
    let e = [-sa, ca, 0.0];
    let n = [-sd * ca, -sd * sa, cd];
    (r, e, n)
}

fn fit_rotation(
    names: &[String],
    a: &BTreeMap<String, Source>,
    b: &BTreeMap<String, Source>,
) -> Rot {
    let mut rows: Vec<([f64; 3], f64, f64)> = Vec::with_capacity(names.len() * 2);
    for name in names {
        let (Some(sa), Some(sb)) = (a.get(name), b.get(name)) else {
            continue;
        };
        let s = sep(sa, sb);
        if !(s.cxx > 0.0 && s.cyy > 0.0) {
            continue;
        }
        let ra = ((sa.ra_deg + sb.ra_deg) * 0.5).to_radians();
        let dec = ((sa.dec_deg + sb.dec_deg) * 0.5).to_radians();
        let (r, e, n) = unit(ra, dec);
        rows.push((cross(r, e), s.dra, 1.0 / s.cxx));
        rows.push((cross(r, n), s.ddec, 1.0 / s.cyy));
    }
    if rows.len() < 6 {
        return Rot::default();
    }

    let mut m = [[0.0f64; 3]; 3];
    let mut v = [0.0f64; 3];
    for (row, y, w) in &rows {
        for i in 0..3 {
            v[i] += w * row[i] * y;
            for j in 0..3 {
                m[i][j] += w * row[i] * row[j];
            }
        }
    }

    let mut aug = [[0.0f64; 6]; 3];
    for i in 0..3 {
        for j in 0..3 {
            aug[i][j] = m[i][j];
        }
        aug[i][3 + i] = 1.0;
    }
    for i in 0..3 {
        let mut p = i;
        for r in i + 1..3 {
            if aug[r][i].abs() > aug[p][i].abs() {
                p = r;
            }
        }
        aug.swap(i, p);
        let d = aug[i][i];
        if d.abs() < 1e-30 {
            return Rot::default();
        }
        for j in 0..6 {
            aug[i][j] /= d;
        }
        for r in 0..3 {
            if r != i {
                let f = aug[r][i];
                for j in 0..6 {
                    aug[r][j] -= f * aug[i][j];
                }
            }
        }
    }
    let mut inv = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            inv[i][j] = aug[i][3 + j];
        }
    }
    let mut omega = [0.0f64; 3];
    for i in 0..3 {
        omega[i] = (0..3).map(|j| inv[i][j] * v[j]).sum();
    }

    let mut chi2 = 0.0;
    for (row, y, w) in &rows {
        let pred = omega[0] * row[0] + omega[1] * row[1] + omega[2] * row[2];
        chi2 += w * (y - pred) * (y - pred);
    }
    let dof = rows.len() as f64 - 3.0;
    let scale = if dof > 0.0 {
        (chi2 / dof).max(1.0)
    } else {
        1.0
    };

    Rot {
        omega_mas: [
            omega[0] * MAS_PER_RAD,
            omega[1] * MAS_PER_RAD,
            omega[2] * MAS_PER_RAD,
        ],
        sigma_mas: [
            (inv[0][0] * scale).sqrt() * MAS_PER_RAD,
            (inv[1][1] * scale).sqrt() * MAS_PER_RAD,
            (inv[2][2] * scale).sqrt() * MAS_PER_RAD,
        ],
        chi2_dof: chi2 / dof,
        n: names.len(),
    }
}

struct PairStats {
    n: usize,
    median: f64,
    above3: usize,
    above5: usize,
    max: f64,
}

fn pair_stats(
    names: &[String],
    a: &BTreeMap<String, Source>,
    b: &BTreeMap<String, Source>,
) -> PairStats {
    let mut sigmas: Vec<f64> = Vec::with_capacity(names.len());
    let mut max = 0.0f64;
    for name in names {
        if let (Some(sa), Some(sb)) = (a.get(name), b.get(name)) {
            let s = sep(sa, sb).sigma();
            if s.is_finite() {
                sigmas.push(s);
                max = max.max(s);
            }
        }
    }
    let above3 = sigmas.iter().filter(|s| **s > 3.0).count();
    let above5 = sigmas.iter().filter(|s| **s > 5.0).count();
    let median = median(&mut sigmas);
    PairStats {
        n: sigmas.len(),
        median,
        above3,
        above5,
        max,
    }
}

fn verdikt(r: &Rot) -> &'static str {
    let worst = (0..3)
        .map(|i| {
            if r.sigma_mas[i] > 0.0 {
                (r.omega_mas[i] / r.sigma_mas[i]).abs()
            } else {
                0.0
            }
        })
        .fold(0.0f64, f64::max);
    if worst > 5.0 {
        "Rift (>5 sigma, frame level only)"
    } else if worst > 3.0 {
        "Watch (3-5 sigma)"
    } else {
        "Placed (<=3 sigma)"
    }
}

struct Gaia {
    rows: usize,
    all_three_flags: usize,
    positions: BTreeMap<String, Source>,
    motions: BTreeMap<String, GaiaPm>,
    ids: BTreeMap<String, String>,
}

fn read_gaia_gz(bytes: &[u8]) -> Option<Gaia> {
    let mut gaia = Gaia {
        rows: 0,
        all_three_flags: 0,
        positions: BTreeMap::new(),
        motions: BTreeMap::new(),
        ids: BTreeMap::new(),
    };
    let mut pending: Vec<u8> = Vec::new();
    let mut start = 0usize;
    let process = |line: &[u8], gaia: &mut Gaia| {
        if line.len() < 67 {
            return;
        }
        gaia.rows += 1;
        let Ok(icrf_raw) = std::str::from_utf8(&line[46..67]) else {
            return;
        };
        let icrf_name = icrf_raw.trim();
        if let Some(name) = icrf_name.strip_prefix("ICRF ") {
            let name = name.to_string();
            let Ok(source_raw) = std::str::from_utf8(&line[20..39]) else {
                return;
            };
            let source_id = source_raw.trim().to_string();
            let flags = [line[40], line[42], line[44]];
            gaia.ids.insert(name, source_id);
            if flags.iter().all(|f| *f == b'1') {
                gaia.all_three_flags += 1;
            }
        }
    };
    let res = gunzip_stream(Cursor::new(bytes), |chunk| {
        pending.extend_from_slice(chunk);
        while let Some(rel) = pending[start..].iter().position(|b| *b == b'\n') {
            let end = start + rel;
            let line = &pending[start..end];
            process(line, &mut gaia);
            start = end + 1;
        }
        if start > 1 << 20 {
            pending.drain(..start);
            start = 0;
        }
    });
    if res.is_err() {
        return None;
    }
    if start < pending.len() {
        process(&pending[start..], &mut gaia);
    }
    Some(gaia)
}

fn read_gaia_positions(text: &str, gaia: &mut Gaia) {
    let mut lines = text.lines();
    let Some(header_line) = lines.next() else {
        return;
    };
    let header: Vec<String> = header_line
        .split(',')
        .map(|h| h.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let col = |name: &str| header.iter().position(|h| h == name);
    let (Some(id_col), Some(ra_col), Some(dec_col)) = (col("source_id"), col("ra"), col("dec"))
    else {
        return;
    };
    let e_ra_col = col("ra_error");
    let e_dec_col = col("dec_error");
    let pm_ra_col = col("pmra");
    let pm_dec_col = col("pmdec");
    let ref_epoch_col = col("ref_epoch");
    for line in lines {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() <= id_col.max(ra_col).max(dec_col) {
            continue;
        }
        let (Ok(ra), Ok(dec)) = (f[ra_col].parse::<f64>(), f[dec_col].parse::<f64>()) else {
            continue;
        };
        let e_ra_mas = e_ra_col
            .and_then(|i| f.get(i))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        let e_dec_mas = e_dec_col
            .and_then(|i| f.get(i))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        let (Some(e_ra_mas), Some(e_dec_mas)) = (e_ra_mas, e_dec_mas) else {
            continue;
        };
        let pm = pm_ra_col
            .zip(pm_dec_col)
            .zip(ref_epoch_col)
            .and_then(|((ra_i, dec_i), ep_i)| {
                let pm_ra_mas_yr = f.get(ra_i)?.parse::<f64>().ok()?;
                let pm_dec_mas_yr = f.get(dec_i)?.parse::<f64>().ok()?;
                let ref_epoch_year = f.get(ep_i)?.parse::<f64>().ok()?;
                (pm_ra_mas_yr.is_finite()
                    && pm_dec_mas_yr.is_finite()
                    && ref_epoch_year.is_finite())
                .then_some(GaiaPm {
                    pm_ra_mas_yr,
                    pm_dec_mas_yr,
                    ref_epoch_year,
                })
            });
        let names: Vec<String> = gaia
            .ids
            .iter()
            .filter_map(|(name, id)| (id == f[id_col]).then_some(name.clone()))
            .collect();
        for name in names {
            gaia.positions.insert(
                name.clone(),
                Source {
                    name: String::new(),
                    iers: String::new(),
                    defining: false,
                    ra_deg: ra,
                    dec_deg: dec,
                    e_ra_s: e_ra_mas / 1000.0 / 15.0,
                    e_dec_arcsec: e_dec_mas / 1000.0,
                    corr: 0.0,
                    mean_mjd: None,
                },
            );
            if let Some(pm) = pm {
                gaia.motions.insert(name, pm);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let no_gaia = args.iter().any(|a| a == "--no-gaia");

    println!("== Channels");
    let mut loaded = Vec::new();
    for (label, url, named_count) in [
        ("S/X", ICRF3_SX_URL, 4536usize),
        ("K", ICRF3_K_URL, 824),
        ("X/Ka", ICRF3_XKA_URL, 678),
    ] {
        let Some(raw) = fetch_raw_bytes(url) else {
            println!("{label}: fetch void ({url})");
            return;
        };
        let Ok(text) = String::from_utf8(raw) else {
            println!("{label}: not utf8 ({url})");
            return;
        };
        let declared = declared_count(&text);
        let parsed = parse_icrf(&text).len();
        let bytes = text.len();
        println!(
            "{label}: source {url} | bytes {bytes} | header {} | parsed {parsed} | check {}",
            match declared {
                Some(n) => n.to_string(),
                None => "?".into(),
            },
            if declared == Some(parsed) && parsed == named_count {
                "ok"
            } else {
                "MISMATCH"
            }
        );
        loaded.push(parse_icrf(&text));
    }
    let sx = by_name(loaded.remove(0));
    let k = by_name(loaded.remove(0));
    let xka = by_name(loaded.remove(0));

    let d_sx = sx.values().filter(|s| s.defining).count();
    let d_k = k.values().filter(|s| s.defining).count();
    let d_xka = xka.values().filter(|s| s.defining).count();
    println!("\n== Defining (D)");
    println!("S/X {d_sx} | K {d_k} | X/Ka {d_xka}");

    let triple: Vec<String> = sx
        .keys()
        .filter(|n| k.contains_key(*n) && xka.contains_key(*n))
        .cloned()
        .collect();
    let d3: Vec<String> = triple
        .iter()
        .filter(|n| {
            sx.get(*n).map(|s| s.defining).unwrap_or(false)
                && k.get(*n).map(|s| s.defining).unwrap_or(false)
                && xka.get(*n).map(|s| s.defining).unwrap_or(false)
        })
        .cloned()
        .collect();
    println!("\n== Triple intersection");
    println!(
        "triple n = {} | D in all three = {}",
        triple.len(),
        d3.len()
    );

    println!("\n== Sigma (2D, Mahalanobis, correlations)");
    for (label, a, b) in [
        ("S/X - K", &sx, &k),
        ("K - X/Ka", &k, &xka),
        ("S/X - X/Ka", &sx, &xka),
    ] {
        let st = pair_stats(&triple, a, b);
        println!(
            "{label}: n {} | median {:.3} | >3 {:.1}% ({}) | >5 {} | max {:.2}",
            st.n,
            st.median,
            pct(st.above3, st.n),
            st.above3,
            st.above5,
            st.max
        );
    }

    let target = "J074554.0-004417";
    if let (Some(a), Some(b), Some(c)) = (sx.get(target), k.get(target), xka.get(target)) {
        println!(
            "\n== 0743-006 ({target}, IERS {}) | D {} {} {}",
            a.iers, a.defining, b.defining, c.defining
        );
        println!(
            "S/X-K {:.2} | K-X/Ka {:.2} | S/X-X/Ka {:.2} | separation S/X-X/Ka {:.3} mas",
            sep(a, b).sigma(),
            sep(b, c).sigma(),
            sep(a, c).sigma(),
            sep(a, c).sep_mas()
        );
    }

    let mut gaia_names: Vec<String> = Vec::new();
    if !no_gaia {
        println!("\n== Gaia-CRF3");
        match fetch_raw_bytes(GCRF3XM_URL) {
            Some(raw) => {
                if let Some(mut gaia) = read_gaia_gz(&raw) {
                    let gaia_rows = gaia.rows;
                    let ids: Vec<String> = gaia
                        .ids
                        .values()
                        .cloned()
                        .collect::<BTreeSet<String>>()
                        .into_iter()
                        .collect();
                    let sql = format!(
                        "SELECT source_id, ra, dec, ra_error, dec_error, pmra, pmdec, ref_epoch FROM gaiadr3.gaia_source WHERE source_id IN ({})",
                        ids.join(", ")
                    );
                    let tap_url = format!(
                        "{GAIA_TAP_URL}?REQUEST=doQuery&LANG=ADQL&FORMAT=csv&QUERY={}",
                        percent_encode(&sql)
                    );
                    if let Some(pos_raw) = fetch_raw_bytes(&tap_url)
                        && let Ok(pos_text) = String::from_utf8(pos_raw)
                    {
                        read_gaia_positions(&pos_text, &mut gaia);
                    }
                    for (name, src) in gaia.positions.iter_mut() {
                        if let Some(s) = sx.get(name) {
                            src.name = name.clone();
                            src.iers = s.iers.clone();
                            src.defining = s.defining
                                && k.get(name).map(|x| x.defining).unwrap_or(false)
                                && xka.get(name).map(|x| x.defining).unwrap_or(false);
                        }
                        gaia_names.push(name.clone());
                    }
                    let in_triple = triple.iter().filter(|n| gaia.ids.contains_key(*n)).count();
                    println!(
                        "gcrf3xm rows {gaia_rows} | in triple intersection {in_triple}/{} | all three flags {}",
                        triple.len(),
                        gaia.all_three_flags
                    );
                    println!(
                        "Gaia positions loaded {} | triple-intersection coverage {:.1}%",
                        gaia.positions.len(),
                        100.0 * gaia.positions.len() as f64 / triple.len() as f64
                    );
                    if !gaia.positions.is_empty() {
                        let st = pair_stats(&gaia_names, &gaia.positions, &sx);
                        println!(
                            "Gaia - S/X: n {} | median {:.3} | >3 {:.1}% ({}) | >5 {} | max {:.2}",
                            st.n,
                            st.median,
                            pct(st.above3, st.n),
                            st.above3,
                            st.above5,
                            st.max
                        );
                        let gd3: Vec<String> = gaia_names
                            .iter()
                            .filter(|n| gaia.positions.get(*n).map(|s| s.defining).unwrap_or(false))
                            .cloned()
                            .collect();
                        let r = fit_rotation(&gd3, &gaia.positions, &sx);
                        println!(
                            "Gaia-S/X Rotation (D3 n {}): omega [{:+.3} {:+.3} {:+.3}] mas, sigma [{:.3} {:.3} {:.3}], chi2/dof {:.1} -> {}",
                            r.n,
                            r.omega_mas[0],
                            r.omega_mas[1],
                            r.omega_mas[2],
                            r.sigma_mas[0],
                            r.sigma_mas[1],
                            r.sigma_mas[2],
                            r.chi2_dof,
                            verdikt(&r)
                        );
                        let mut shifted: BTreeMap<String, Source> = BTreeMap::new();
                        let mut pm_absent = 0usize;
                        let mut epoch_absent = 0usize;
                        for (name, src) in &gaia.positions {
                            let Some(pm) = gaia.motions.get(name) else {
                                pm_absent += 1;
                                continue;
                            };
                            let Some(mean_mjd) = sx.get(name).and_then(|radio| radio.mean_mjd)
                            else {
                                epoch_absent += 1;
                                continue;
                            };
                            if let Some(adjusted) = shifted_position(src, pm, mean_mjd) {
                                shifted.insert(name.clone(), adjusted);
                            }
                        }
                        let shifted_d3: Vec<String> = gd3
                            .iter()
                            .filter(|name| shifted.contains_key(*name))
                            .cloned()
                            .collect();
                        let corr = fit_rotation(&shifted_d3, &shifted, &sx);
                        println!(
                            "Gaia-S/X proper-motion correction (pm absent {}, radio epoch absent {}): shifted {} of {}, D3 n {}",
                            pm_absent,
                            epoch_absent,
                            shifted.len(),
                            gaia.positions.len(),
                            shifted_d3.len()
                        );
                        if corr.n > 0 {
                            println!(
                                "Gaia-S/X Rotation after proper motion (D3 n {}): omega [{:+.3} {:+.3} {:+.3}] mas, sigma [{:.3} {:.3} {:.3}], chi2/dof {:.1} -> {}",
                                corr.n,
                                corr.omega_mas[0],
                                corr.omega_mas[1],
                                corr.omega_mas[2],
                                corr.sigma_mas[0],
                                corr.sigma_mas[1],
                                corr.sigma_mas[2],
                                corr.chi2_dof,
                                verdikt(&corr)
                            );
                            let before = pair_stats(&gaia_names, &gaia.positions, &sx);
                            let after = pair_stats(&gaia_names, &shifted, &sx);
                            println!(
                                "Gaia-S/X separation before/after proper motion: n {} / {} | median {:.3} / {:.3} | >5 {} / {} | max {:.2} / {:.2}",
                                before.n,
                                after.n,
                                before.median,
                                after.median,
                                before.above5,
                                after.above5,
                                before.max,
                                after.max
                            );
                        } else {
                            println!(
                                "Gaia-S/X proper-motion rotation pending — no shifted defining anchor carries pm and radio epoch"
                            );
                        }
                    }
                    if let Some(path) = arg_value(&args, "--missing-out") {
                        let missing: Vec<&String> = triple
                            .iter()
                            .filter(|n| !gaia.positions.contains_key(*n))
                            .collect();
                        let mut out = String::from("iers,ra_deg,dec_deg\n");
                        for name in &missing {
                            if let Some(src) = sx.get(*name) {
                                out.push_str(&format!(
                                    "{},{:.9},{:.9}\n",
                                    src.iers, src.ra_deg, src.dec_deg
                                ));
                            }
                        }
                        match std::fs::write(&path, out) {
                            Ok(()) => {
                                println!("missing Gaia anchors: {} -> {}", missing.len(), path)
                            }
                            Err(e) => println!("missing-out {path}: {e}"),
                        }
                    }
                    if let Some(path) = arg_value(&args, "--gaia-map-out") {
                        let mut out = String::from("iers,gaia_source_id,ra_deg,dec_deg\n");
                        for name in &triple {
                            let (Some(id), Some(src)) = (gaia.ids.get(name), sx.get(name)) else {
                                continue;
                            };
                            out.push_str(&format!(
                                "{},{},{:.9},{:.9}\n",
                                src.iers, id, src.ra_deg, src.dec_deg
                            ));
                        }
                        match std::fs::write(&path, out) {
                            Ok(()) => println!("Gaia anchor map -> {path}"),
                            Err(e) => println!("gaia-map-out {path}: {e}"),
                        }
                    }
                } else {
                    println!("gcrf3xm absent or unreadable: {GCRF3XM_URL}");
                }
            }
            None => println!("gcrf3xm fetch void: {GCRF3XM_URL}"),
        }
    }

    println!("\n== Structure candidates (individual sources, max pair sigma)");
    let mut structure: Vec<(String, f64, f64, f64, bool, bool, bool, String)> = Vec::new();
    for name in &triple {
        let (a, b, c) = (
            sx.get(name).unwrap(),
            k.get(name).unwrap(),
            xka.get(name).unwrap(),
        );
        let s1 = sep(a, b).sigma();
        let s2 = sep(b, c).sigma();
        let s3 = sep(a, c).sigma();
        let m = s1.max(s2).max(s3);
        if m > 5.0 {
            structure.push((
                name.clone(),
                s1,
                s2,
                s3,
                a.defining,
                b.defining,
                c.defining,
                a.iers.clone(),
            ));
        }
    }
    structure.sort_by(|x, y| {
        y.1.max(y.2)
            .max(y.3)
            .partial_cmp(&x.1.max(x.2).max(x.3))
            .unwrap()
    });
    println!("n(>5) = {}", structure.len());
    for (name, s1, s2, s3, da, db, dc, iers) in structure.iter().take(15) {
        println!(
            "{name} {iers} D[{}{}{}] | SX-K {:.2} | K-XKa {:.2} | SX-XKa {:.2}",
            if *da { "D" } else { "-" },
            if *db { "D" } else { "-" },
            if *dc { "D" } else { "-" },
            s1,
            s2,
            s3
        );
    }

    println!("\n== Frame suspicion (ensemble of D3 sources, rotation a-b)");
    for (label, a, b) in [
        ("S/X - K", &sx, &k),
        ("K - X/Ka", &k, &xka),
        ("S/X - X/Ka", &sx, &xka),
    ] {
        let r = fit_rotation(&d3, a, b);
        let worst = (0..3)
            .map(|i| {
                if r.sigma_mas[i] > 0.0 {
                    (r.omega_mas[i] / r.sigma_mas[i]).abs()
                } else {
                    0.0
                }
            })
            .fold(0.0f64, f64::max);
        println!(
            "{label}: n {} | omega [{:+.3} {:+.3} {:+.3}] mas | sigma [{:.3} {:.3} {:.3}] | max {:.2} sigma | chi2/dof {:.1} -> {}",
            r.n,
            r.omega_mas[0],
            r.omega_mas[1],
            r.omega_mas[2],
            r.sigma_mas[0],
            r.sigma_mas[1],
            r.sigma_mas[2],
            worst,
            r.chi2_dof,
            verdikt(&r)
        );
    }

    println!("\n== Frame suspicion (ensemble of D in S/X, 303)");
    let d_sx: Vec<String> = sx
        .iter()
        .filter(|(_, s)| s.defining)
        .map(|(n, _)| n.clone())
        .collect();
    println!("D in S/X: {}", d_sx.len());
    for (label, b) in [("S/X - K", &k), ("S/X - X/Ka", &xka)] {
        let names: Vec<String> = d_sx
            .iter()
            .filter(|n| b.contains_key(*n))
            .cloned()
            .collect();
        let r = fit_rotation(&names, &sx, b);
        let worst = (0..3)
            .map(|i| {
                if r.sigma_mas[i] > 0.0 {
                    (r.omega_mas[i] / r.sigma_mas[i]).abs()
                } else {
                    0.0
                }
            })
            .fold(0.0f64, f64::max);
        println!(
            "{label}: n {} | omega [{:+.3} {:+.3} {:+.3}] mas | sigma [{:.3} {:.3} {:.3}] | max {:.2} sigma | chi2/dof {:.1} -> {}",
            r.n,
            r.omega_mas[0],
            r.omega_mas[1],
            r.omega_mas[2],
            r.sigma_mas[0],
            r.sigma_mas[1],
            r.sigma_mas[2],
            worst,
            r.chi2_dof,
            verdikt(&r)
        );
    }

    println!("\n== Limits");
    println!(
        "S/X and K/X/Ka share telescopes and source structure: the triple intersection is a consistency test,"
    );
    println!(
        "not a proof of independence. Gaia-CRF3 is the optical counter-line, but only for the"
    );
    println!("intersected subset and with its own epoch and systematics. Error bars are formal;");
    println!(
        "chi2/dof > 1 indicates underestimated formal errors or real core shift, not a frame rift."
    );
}
