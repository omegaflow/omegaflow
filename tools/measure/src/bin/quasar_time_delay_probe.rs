use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};

const UA: &str = "omegaflow-quasar-time-delay/1.0";
const DEFAULT_URL: &str =
    "https://zenodo.org/api/records/5060008/files/SDSS%20J1206%2B4332.zip/content";
const DEFAULT_MEMBER_A: &str = "SDSS J1206+4332/SDSS J1206+4332_A.dat";
const DEFAULT_MEMBER_B: &str = "SDSS J1206+4332/SDSS J1206+4332_B.dat";
const PAPER_DELAY_DAYS: f64 = 111.8;
const PAPER_DELAY_PLUS: f64 = 2.4;
const PAPER_DELAY_MINUS: f64 = 2.7;
const ADOPTED_H0: f64 = 73.3;
const ADOPTED_H0_PLUS: f64 = 1.7;
const ADOPTED_H0_MINUS: f64 = 1.8;
const ADOPTED_DDT_MPC: f64 = 5769.0;
const ADOPTED_DDT_MINUS: f64 = 471.0;
const ADOPTED_DDT_PLUS: f64 = 589.0;
const MIN_PAIRS: usize = 20;

#[derive(Clone, Copy)]
struct Point {
    t: f64,
    mag: f64,
    err: f64,
}

#[derive(Clone, Copy)]
struct Bin {
    t: f64,
    mag: f64,
    err: f64,
}

struct Fit {
    tau: f64,
    rms: f64,
    n: usize,
}

struct Options {
    zip: Option<PathBuf>,
    a_path: Option<PathBuf>,
    b_path: Option<PathBuf>,
    url: String,
    member_a: String,
    member_b: String,
    bin_days: f64,
    max_gap_days: f64,
    scan_min: f64,
    scan_max: f64,
    step: f64,
    bootstrap: usize,
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn positive(args: &[String], flag: &str, default: f64) -> Result<f64, String> {
    match arg_value(args, flag) {
        Some(raw) => match raw.parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => Ok(v),
            _ => Err(format!(
                "{flag} requires a positive finite number, got {raw}"
            )),
        },
        None => Ok(default),
    }
}

fn finite(args: &[String], flag: &str, default: f64) -> Result<f64, String> {
    match arg_value(args, flag) {
        Some(raw) => match raw.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(v),
            _ => Err(format!("{flag} requires a finite number, got {raw}")),
        },
        None => Ok(default),
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: quasar_time_delay_probe [--zip <path>] [--a <path> --b <path>] [--url <url>] [--member-a <name>] [--member-b <name>] [--bin-days <f64>] [--max-gap-days <f64>] [--scan-min <f64>] [--scan-max <f64>] [--step <f64>] [--bootstrap <n>]"
    );
    exit(2);
}

fn parse_options() -> Result<Options, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
    }
    let bootstrap = match arg_value(&args, "--bootstrap") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| format!("--bootstrap requires a non-negative integer, got {raw}"))?,
        None => 200,
    };
    let bin_days = positive(&args, "--bin-days", 10.0)?;
    let max_gap_days = positive(&args, "--max-gap-days", 3.0 * bin_days)?;
    let scan_min = finite(&args, "--scan-min", -400.0)?;
    let scan_max = finite(&args, "--scan-max", 400.0)?;
    let step = positive(&args, "--step", 0.5)?;
    if scan_max <= scan_min {
        return Err("--scan-max must be greater than --scan-min".to_string());
    }
    Ok(Options {
        zip: arg_value(&args, "--zip").map(PathBuf::from),
        a_path: arg_value(&args, "--a").map(PathBuf::from),
        b_path: arg_value(&args, "--b").map(PathBuf::from),
        url: match arg_value(&args, "--url") {
            Some(value) => value,
            None => DEFAULT_URL.to_string(),
        },
        member_a: match arg_value(&args, "--member-a") {
            Some(value) => value,
            None => DEFAULT_MEMBER_A.to_string(),
        },
        member_b: match arg_value(&args, "--member-b") {
            Some(value) => value,
            None => DEFAULT_MEMBER_B.to_string(),
        },
        bin_days,
        max_gap_days,
        scan_min,
        scan_max,
        step,
        bootstrap,
    })
}

fn sha256_bytes(bytes: &[u8]) -> Option<String> {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    {
        let mut stdin = child.stdin.take()?;
        stdin.write_all(bytes).ok()?;
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    text.split_whitespace().next().map(|s| s.to_string())
}

fn fetch_zip(url: &str) -> Option<PathBuf> {
    let dest = env::temp_dir().join(format!(
        "omegaflow_quasar_time_delay_{}.zip",
        std::process::id()
    ));
    let out = Command::new("curl")
        .arg("-sSL")
        .arg("-m")
        .arg("600")
        .arg("-A")
        .arg(UA)
        .arg("-o")
        .arg(&dest)
        .arg(url)
        .status()
        .ok()?;
    if out.success() && dest.is_file() {
        Some(dest)
    } else {
        let _ = fs::remove_file(&dest);
        None
    }
}

fn read_zip_member(zip: &Path, member: &str) -> Option<String> {
    let out = Command::new("unzip")
        .arg("-p")
        .arg(zip)
        .arg(member)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn parse_dat(text: &str) -> Result<Vec<Point>, String> {
    let mut points = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        if fields.len() < 3 {
            continue;
        }
        let parsed = (
            fields[0].parse::<f64>(),
            fields[1].parse::<f64>(),
            fields[2].parse::<f64>(),
        );
        let (Ok(t), Ok(mag), Ok(err)) = parsed else {
            return Err(format!(
                "light-curve row {} is not t mag err: {trimmed}",
                line_no + 1
            ));
        };
        if !(t.is_finite() && mag.is_finite() && err.is_finite() && err > 0.0) {
            return Err(format!(
                "light-curve row {} has a non-finite value or non-positive uncertainty: {trimmed}",
                line_no + 1
            ));
        }
        points.push(Point { t, mag, err });
    }
    if points.len() < MIN_PAIRS {
        return Err(format!(
            "light curve carries {} points; at least {MIN_PAIRS} are required",
            points.len()
        ));
    }
    points.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(points)
}

fn bin_points(points: &[Point], bin_days: f64) -> Vec<Bin> {
    let mut bins: Vec<(i64, f64, f64, f64)> = Vec::new();
    for p in points {
        let key = (p.t / bin_days).floor() as i64;
        let w = 1.0 / (p.err * p.err);
        match bins.iter_mut().find(|b| b.0 == key) {
            Some(b) => {
                b.1 += w;
                b.2 += w * p.t;
                b.3 += w * p.mag;
            }
            None => bins.push((key, w, w * p.t, w * p.mag)),
        }
    }
    bins.sort_by_key(|b| b.0);
    bins.into_iter()
        .filter_map(|(_, sw, wt, wm)| {
            if sw > 0.0 {
                Some(Bin {
                    t: wt / sw,
                    mag: wm / sw,
                    err: 1.0 / sw.sqrt(),
                })
            } else {
                None
            }
        })
        .collect()
}

fn interpolate(bins: &[Bin], t: f64, max_gap: f64) -> Option<(f64, f64)> {
    let first = bins.first()?;
    let last = bins.last()?;
    if t < first.t || t > last.t {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = bins.len() - 1;
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if bins[mid].t <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let a = bins[lo];
    let b = bins[hi];
    if b.t - a.t > max_gap {
        return None;
    }
    if b.t == a.t {
        return Some((a.mag, a.err));
    }
    let w = (t - a.t) / (b.t - a.t);
    let mag = a.mag + w * (b.mag - a.mag);
    let err = ((1.0 - w) * a.err).hypot(w * b.err);
    Some((mag, err))
}

fn fit_at(
    ab: &[Bin],
    bb: &[Bin],
    tau: f64,
    max_gap: f64,
    indices: Option<&[usize]>,
) -> Option<Fit> {
    let t_ref = ab.first()?.t;
    let mut sw = 0.0;
    let mut swx = 0.0;
    let mut swy = 0.0;
    let mut swxx = 0.0;
    let mut swxy = 0.0;
    let mut rows: Vec<(f64, f64, f64)> = Vec::new();
    let count = indices.map(|v| v.len()).unwrap_or(ab.len());
    for k in 0..count {
        let pos = match indices {
            Some(v) => v[k],
            None => k,
        };
        let Some(a) = ab.get(pos) else {
            continue;
        };
        let Some((mb, eb)) = interpolate(bb, a.t + tau, max_gap) else {
            continue;
        };
        let y = a.mag - mb;
        let w = 1.0 / (a.err * a.err + eb * eb);
        if !(y.is_finite() && w.is_finite() && w > 0.0) {
            continue;
        }
        let x = a.t - t_ref;
        sw += w;
        swx += w * x;
        swy += w * y;
        swxx += w * x * x;
        swxy += w * x * y;
        rows.push((x, y, w));
    }
    if rows.len() < MIN_PAIRS {
        return None;
    }
    let det = sw * swxx - swx * swx;
    if !(det.is_finite() && det.abs() > 1e-18) {
        return None;
    }
    let c = (swy * swxx - swx * swxy) / det;
    let s = (sw * swxy - swx * swy) / det;
    let mut chi2 = 0.0;
    for (x, y, w) in &rows {
        let r = y - (c + s * x);
        chi2 += w * r * r;
    }
    let n = rows.len();
    Some(Fit {
        tau,
        rms: (chi2 / n as f64).sqrt(),
        n,
    })
}

fn scan_best(
    ab: &[Bin],
    bb: &[Bin],
    max_gap: f64,
    scan_min: f64,
    scan_max: f64,
    step: f64,
    indices: Option<&[usize]>,
) -> Option<Fit> {
    let mut best: Option<Fit> = None;
    let mut k = 0usize;
    loop {
        let tau = scan_min + k as f64 * step;
        if tau > scan_max + 1e-9 {
            break;
        }
        if let Some(fit) = fit_at(ab, bb, tau, max_gap, indices)
            && best.as_ref().is_none_or(|b| fit.rms < b.rms)
        {
            best = Some(fit);
        }
        k += 1;
    }
    best
}

fn lcg_next(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 11) as f64) / ((1u64 << 53) as f64)
}

fn bootstrap_delays(
    ab: &[Bin],
    bb: &[Bin],
    max_gap: f64,
    scan_min: f64,
    scan_max: f64,
    n_boot: usize,
) -> Vec<f64> {
    if n_boot == 0 || ab.is_empty() {
        return Vec::new();
    }
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut out = Vec::with_capacity(n_boot);
    for _ in 0..n_boot {
        let mut idx = Vec::with_capacity(ab.len());
        for _ in 0..ab.len() {
            let r = lcg_next(&mut state);
            idx.push(((r * ab.len() as f64) as usize).min(ab.len() - 1));
        }
        if let Some(fit) = scan_best(ab, bb, max_gap, scan_min, scan_max, 1.0, Some(&idx)) {
            out.push(fit.tau);
        }
    }
    out
}

fn main() {
    let opts = match parse_options() {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("quasar_time_delay_probe: {msg}");
            exit(2);
        }
    };

    let mut downloaded: Option<PathBuf> = None;
    let (zip_path, data_source, data_bytes) = if let (Some(a_path), Some(b_path)) =
        (&opts.a_path, &opts.b_path)
    {
        (
            None,
            format!("{} + {}", a_path.display(), b_path.display()),
            None,
        )
    } else {
        let zip = match &opts.zip {
            Some(path) => path.clone(),
            None => match fetch_zip(&opts.url) {
                Some(path) => {
                    downloaded = Some(path.clone());
                    path
                }
                None => {
                    eprintln!(
                        "quasar_time_delay_probe: {} fetch void — the light curves stay unmeasured",
                        opts.url
                    );
                    exit(1);
                }
            },
        };
        let bytes = match fs::read(&zip) {
            Ok(b) => b,
            Err(e) => {
                eprintln!(
                    "quasar_time_delay_probe: {} not readable: {e} — the light curves stay unmeasured",
                    zip.display()
                );
                exit(1);
            }
        };
        let source = match &opts.zip {
            Some(_) => format!("{}", zip.display()),
            None => format!("{} -> {}", opts.url, zip.display()),
        };
        (Some(zip), source, Some(bytes))
    };

    let (text_a, text_b) = if let (Some(a_path), Some(b_path)) = (&opts.a_path, &opts.b_path) {
        let a = match fs::read_to_string(a_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!(
                    "quasar_time_delay_probe: {} not readable: {e} — the light curves stay unmeasured",
                    a_path.display()
                );
                exit(1);
            }
        };
        let b = match fs::read_to_string(b_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!(
                    "quasar_time_delay_probe: {} not readable: {e} — the light curves stay unmeasured",
                    b_path.display()
                );
                exit(1);
            }
        };
        (a, b)
    } else {
        let zip = match &zip_path {
            Some(z) => z,
            None => {
                eprintln!(
                    "quasar_time_delay_probe: no zip path — the light curves stay unmeasured"
                );
                exit(1);
            }
        };
        let a = match read_zip_member(zip, &opts.member_a) {
            Some(t) => t,
            None => {
                eprintln!(
                    "quasar_time_delay_probe: member absent in {}: {}",
                    zip.display(),
                    opts.member_a
                );
                exit(1);
            }
        };
        let b = match read_zip_member(zip, &opts.member_b) {
            Some(t) => t,
            None => {
                eprintln!(
                    "quasar_time_delay_probe: member absent in {}: {}",
                    zip.display(),
                    opts.member_b
                );
                exit(1);
            }
        };
        (a, b)
    };

    let points_a = match parse_dat(&text_a) {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("quasar_time_delay_probe: curve A: {msg} — unmeasured");
            exit(1);
        }
    };
    let points_b = match parse_dat(&text_b) {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("quasar_time_delay_probe: curve B: {msg} — unmeasured");
            exit(1);
        }
    };
    let bins_a = bin_points(&points_a, opts.bin_days);
    let bins_b = bin_points(&points_b, opts.bin_days);
    if bins_a.len() < MIN_PAIRS || bins_b.len() < MIN_PAIRS {
        eprintln!(
            "quasar_time_delay_probe: binned curves carry {} and {} bins; at least {} are required — unmeasured",
            bins_a.len(),
            bins_b.len(),
            MIN_PAIRS
        );
        exit(1);
    }

    let best = match scan_best(
        &bins_a,
        &bins_b,
        opts.max_gap_days,
        opts.scan_min,
        opts.scan_max,
        opts.step,
        None,
    ) {
        Some(f) => f,
        None => {
            eprintln!(
                "quasar_time_delay_probe: no time shift yields enough paired bins — unmeasured"
            );
            exit(1);
        }
    };

    let taus = bootstrap_delays(
        &bins_a,
        &bins_b,
        opts.max_gap_days,
        opts.scan_min,
        opts.scan_max,
        opts.bootstrap,
    );
    let boot_n = taus.len();
    let mut boot_summary: Option<(f64, f64, f64, f64)> = None;
    if boot_n > 0 {
        let n = boot_n as f64;
        let mean = taus.iter().sum::<f64>() / n;
        let sd = (taus.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / n).sqrt();
        let mut sorted = taus;
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p16 = sorted[((sorted.len() as f64 * 0.16) as usize).min(sorted.len() - 1)];
        let p84 = sorted[((sorted.len() as f64 * 0.84) as usize).min(sorted.len() - 1)];
        boot_summary = Some((mean, sd, p16, p84));
    }

    let sha = data_bytes.as_deref().and_then(sha256_bytes);
    let deviation = best.tau - PAPER_DELAY_DAYS;

    println!("quasar time-delay probe — Arm A");
    println!("lens: SDSS J1206+4332");
    println!("data: {data_source}");
    if let Some(hash) = &sha {
        println!("sha256: {hash}");
    }
    println!(
        "license/record: Zenodo 10.5281/zenodo.5060008 (CC BY 4.0), COSMOGRAIL light curves, Donnan et al. 2021"
    );
    println!(
        "points: A {} | B {} | bins (bin {:.3} d, max interpolation gap {:.3} d): A {} | B {}",
        points_a.len(),
        points_b.len(),
        opts.bin_days,
        opts.max_gap_days,
        bins_a.len(),
        bins_b.len()
    );
    println!(
        "method: weighted binned cross-correlation of A(t) against B(t+tau), difference fitted with offset and linear slope (slow microlensing trend); weighted by bin uncertainties"
    );
    println!(
        "scan: tau {:.3} .. {:.3} d, step {:.3} d",
        opts.scan_min, opts.scan_max, opts.step
    );
    println!(
        "measured delay: tau = {:.3} d (chi2/n = {:.4}, pairs {})",
        best.tau, best.rms, best.n
    );
    if let Some((mean, sd, p16, p84)) = boot_summary {
        println!(
            "bootstrap ({} resamples): mean {:.3} d, sd {:.3} d, 16-84% [{:.3}, {:.3}] d",
            boot_n, mean, sd, p16, p84
        );
    } else {
        println!("bootstrap: none declared");
    }
    println!(
        "paper delay: {:.1} +{:.1}/-{:.1} d (H0LiCOW IX, Birrer et al. 2019, MNRAS 484, 4726, arXiv:1809.01274)",
        PAPER_DELAY_DAYS, PAPER_DELAY_PLUS, PAPER_DELAY_MINUS
    );
    println!("deviation measured - paper: {deviation:+.3} d");
    println!("mass-sheet degeneracy (MST):");
    println!(
        "  model: kappa_lambda = lambda*kappa + (1-lambda), gamma_lambda = lambda*gamma; D_dt(lambda) = D_dt/lambda"
    );
    println!(
        "  adopted H0 (H0LiCOW XIII combined, Wong et al. 2020, MNRAS 498, 1420): {:.1} +{:.1}/-{:.1} km/s/Mpc",
        ADOPTED_H0, ADOPTED_H0_PLUS, ADOPTED_H0_MINUS
    );
    println!(
        "  adopted D_dt for J1206 (H0LiCOW XIII table): {:.0} -{:.0}/+{:.0} Mpc",
        ADOPTED_DDT_MPC, ADOPTED_DDT_MINUS, ADOPTED_DDT_PLUS
    );
    println!(
        "  H0(lambda) = lambda * {:.1} km/s/Mpc -> dH0/dlambda = +{:.1} km/s/Mpc per unit lambda ({:.1}% of H0 per unit lambda)",
        ADOPTED_H0, ADOPTED_H0, ADOPTED_H0
    );
    println!(
        "  D_dt(lambda) = {:.0}/lambda Mpc -> dD_dt/dlambda = -{:.0} Mpc per unit lambda",
        ADOPTED_DDT_MPC, ADOPTED_DDT_MPC
    );
    println!(
        "  shift per 0.05 in lambda: dH0 = {:+.3} km/s/Mpc, dD_dt = {:+.1} Mpc",
        0.05 * ADOPTED_H0,
        -0.05 * ADOPTED_DDT_MPC
    );

    if let Some(path) = downloaded {
        let _ = fs::remove_file(path);
    }
}
