use std::env;
use std::fmt::Write as _;
use std::fs;
use std::process::exit;

use omegaflow::archivar::camera_angles::{CameraAngleFrame, parse_camera_angles};

const DEFAULT_IN: &str = "sources/ser.im-ldi.com/mariner_m10_camera_angles.txt";
const UNVERIFIED_RATIO: f64 = 2.0;

#[derive(Clone, Debug)]
struct Pose {
    frame_id: String,
    source: String,
    c1: f64,
    c2: f64,
    c3: f64,
    residual_px: f64,
}

fn parse_poses(text: &str) -> Option<Vec<Pose>> {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header: Vec<String> = lines
        .next()?
        .split(',')
        .map(|h| h.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let col = |name: &str| header.iter().position(|h| h == name);
    let (Some(id_col), Some(source_col), Some(c1_col), Some(c2_col), Some(c3_col), Some(res_col)) = (
        col("frame_id"),
        col("source"),
        col("c1"),
        col("c2"),
        col("c3"),
        col("residual_px"),
    ) else {
        return None;
    };
    let mut out = Vec::new();
    for line in lines {
        let fields: Vec<&str> = line
            .split(',')
            .map(|f| f.trim().trim_matches('"'))
            .collect();
        let Some(at) = fields.len().checked_sub(1) else {
            continue;
        };
        if [id_col, source_col, c1_col, c2_col, c3_col, res_col]
            .iter()
            .any(|c| *c > at)
        {
            continue;
        }
        let source = fields[source_col];
        if source != "G1" && source != "G2" {
            continue;
        }
        let numbers: Option<Vec<f64>> = [c1_col, c2_col, c3_col, res_col]
            .iter()
            .map(|c| fields[*c].parse::<f64>().ok())
            .collect();
        let Some(numbers) = numbers else {
            continue;
        };
        if numbers.iter().any(|v| !v.is_finite()) {
            continue;
        }
        out.push(Pose {
            frame_id: fields[id_col].to_string(),
            source: source.to_string(),
            c1: numbers[0],
            c2: numbers[1],
            c3: numbers[2],
            residual_px: numbers[3],
        });
    }
    Some(out)
}

fn wrap_deg(delta: f64) -> f64 {
    let wrapped = (delta + 180.0).rem_euclid(360.0) - 180.0;
    wrapped
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", other as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

struct Span {
    min: f64,
    max: f64,
    sum: f64,
    n: usize,
}

impl Span {
    fn new() -> Self {
        Span {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            sum: 0.0,
            n: 0,
        }
    }

    fn push(&mut self, v: f64) {
        if v < self.min {
            self.min = v;
        }
        if v > self.max {
            self.max = v;
        }
        self.sum += v;
        self.n += 1;
    }

    fn mean(&self) -> f64 {
        self.sum / self.n as f64
    }

    fn ratio(&self) -> f64 {
        self.max / self.min
    }
}

fn magnitude(f: &CameraAngleFrame) -> f64 {
    (f.sx * f.sx + f.sy * f.sy + f.sz * f.sz).sqrt()
}

fn main() {
    let mut in_path = DEFAULT_IN.to_string();
    let mut out_path: Option<String> = None;
    let mut poses_path: Option<String> = None;
    let mut json_out: Option<String> = None;
    let mut manifest_out: Option<String> = None;
    let mut oc_out: Option<String> = None;
    let mut holdout_every: Option<usize> = None;

    let args: Vec<String> = env::args().collect();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--in" => {
                i += 1;
                match args.get(i) {
                    Some(v) => in_path = v.clone(),
                    None => {
                        eprintln!("--in requires a path");
                        exit(2);
                    }
                }
            }
            "--out" => {
                i += 1;
                match args.get(i) {
                    Some(v) => out_path = Some(v.clone()),
                    None => {
                        eprintln!("--out requires a name");
                        exit(2);
                    }
                }
            }
            "--poses" => {
                i += 1;
                match args.get(i) {
                    Some(v) => poses_path = Some(v.clone()),
                    None => {
                        eprintln!("--poses requires a path");
                        exit(2);
                    }
                }
            }
            "--json-out" => {
                i += 1;
                match args.get(i) {
                    Some(v) => json_out = Some(v.clone()),
                    None => {
                        eprintln!("--json-out requires a path");
                        exit(2);
                    }
                }
            }
            "--manifest-out" => {
                i += 1;
                match args.get(i) {
                    Some(v) => manifest_out = Some(v.clone()),
                    None => {
                        eprintln!("--manifest-out requires a path");
                        exit(2);
                    }
                }
            }
            "--oc-out" => {
                i += 1;
                match args.get(i) {
                    Some(v) => oc_out = Some(v.clone()),
                    None => {
                        eprintln!("--oc-out requires a path");
                        exit(2);
                    }
                }
            }
            "--holdout-every" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(v) if v >= 2 => holdout_every = Some(v),
                    _ => {
                        eprintln!("--holdout-every requires an integer >= 2");
                        exit(2);
                    }
                }
            }
            other => {
                eprintln!("unknown argument: {other}");
                exit(2);
            }
        }
        i += 1;
    }

    let text = match fs::read_to_string(&in_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("input not readable: {in_path}: {e}");
            exit(2);
        }
    };

    let frames = parse_camera_angles(&text);
    if frames.is_empty() {
        eprintln!("no camera-angle records parsed from {in_path}");
        exit(2);
    }

    let mut ordered = frames;
    ordered.sort_by(|a, b| a.jd.total_cmp(&b.jd));

    let jd_min = ordered[0].jd;
    let jd_max = ordered[ordered.len() - 1].jd;

    let mut overall = Span::new();
    for f in &ordered {
        overall.push(magnitude(f));
    }

    let gaps: Vec<f64> = ordered
        .windows(2)
        .map(|w| w[1].jd - w[0].jd)
        .filter(|g| *g > 0.0)
        .collect();

    let max_gap = gaps.iter().copied().fold(0.0f64, f64::max);
    let mut sorted_gaps = gaps.clone();
    sorted_gaps.sort_by(|a, b| a.total_cmp(b));
    let median_gap = if sorted_gaps.is_empty() {
        0.0
    } else {
        sorted_gaps[sorted_gaps.len() / 2]
    };

    const SEP_FACTOR: f64 = 1000.0;
    let has_separator = !gaps.is_empty() && max_gap >= SEP_FACTOR * median_gap;

    let (threshold, max_intra, min_inter) = if has_separator {
        let t = max_gap / 2.0;
        let intra = gaps
            .iter()
            .copied()
            .filter(|g| *g < t)
            .fold(0.0f64, f64::max);
        let inter = gaps
            .iter()
            .copied()
            .filter(|g| *g >= t)
            .fold(f64::INFINITY, f64::min);
        (t, intra, inter)
    } else {
        (f64::INFINITY, max_gap, 0.0)
    };

    let mut clusters: Vec<Vec<CameraAngleFrame>> = Vec::new();
    let mut current: Vec<CameraAngleFrame> = Vec::new();
    for f in ordered {
        if let Some(prev) = current.last()
            && f.jd - prev.jd > threshold
        {
            clusters.push(std::mem::take(&mut current));
        }
        current.push(f);
    }
    if !current.is_empty() {
        clusters.push(current);
    }

    let mut out = String::new();
    let _ = writeln!(out, "m10 camera angles — geometry report");
    let _ = writeln!(out, "source: {in_path}");
    let _ = writeln!(out, "records parsed: {}", overall.n);
    let _ = writeln!(out, "jd span: {jd_min:.6} .. {jd_max:.6}");
    let _ = writeln!(
        out,
        "gap measurement: largest gap {max_gap:.6} d, median positive gap {median_gap:.6} d, ratio {:.1}x (separator declared at >= {SEP_FACTOR:.0}x)",
        if median_gap > 0.0 {
            max_gap / median_gap
        } else {
            0.0
        }
    );
    if has_separator {
        let _ = writeln!(
            out,
            "cluster gap threshold: {threshold:.6} d (max intra-cluster gap {max_intra:.6} d, min inter-cluster gap {min_inter:.6} d)"
        );
    } else {
        let _ = writeln!(
            out,
            "cluster gap threshold: none — no encounter separator measured; the file is one cluster"
        );
    }
    let _ = writeln!(
        out,
        "|S| overall km: min {:.3}  max {:.3}  ratio {:.2}x over {} frames",
        overall.min,
        overall.max,
        overall.ratio(),
        overall.n
    );
    if overall.ratio() > UNVERIFIED_RATIO {
        let _ = writeln!(
            out,
            "S-FRAME VERDICT: UNVERIFIED — |S| spans {:.3}..{:.3} km (ratio {:.1}x), not a single range; a target-centred frame holds |S| near-constant. The SXSYSZ origin is not confirmed target-centred; the per-encounter |S| values are measured but the frame is unverified.",
            overall.min,
            overall.max,
            overall.ratio()
        );
    } else {
        let _ = writeln!(
            out,
            "S-FRAME VERDICT: range — |S| spans {:.3}..{:.3} km (ratio {:.2}x), consistent with a target-centred frame within the {UNVERIFIED_RATIO:.1}x tolerance.",
            overall.min,
            overall.max,
            overall.ratio()
        );
    }

    for (idx, cluster) in clusters.iter().enumerate() {
        let mut s_span = Span::new();
        let mut c1 = Span::new();
        let mut c2 = Span::new();
        let mut c3 = Span::new();
        let mut s_min_frame: Option<(f64, String, f64)> = None;
        let mut fds_min: Option<(u64, String)> = None;
        let mut fds_max: Option<(u64, String)> = None;
        let mut jd_lo = cluster[0].jd;
        let mut jd_hi = cluster[0].jd;

        for f in cluster {
            let m = magnitude(f);
            s_span.push(m);
            c1.push(f.c1);
            c2.push(f.c2);
            c3.push(f.c3);
            if f.jd < jd_lo {
                jd_lo = f.jd;
            }
            if f.jd > jd_hi {
                jd_hi = f.jd;
            }
            if s_min_frame.as_ref().is_none_or(|(_, _, mv)| m < *mv) {
                s_min_frame = Some((f.jd, f.fds.clone(), m));
            }
            if let Ok(v) = f.fds.parse::<u64>() {
                if fds_min.as_ref().is_none_or(|(mv, _)| v < *mv) {
                    fds_min = Some((v, f.fds.clone()));
                }
                if fds_max.as_ref().is_none_or(|(mv, _)| v > *mv) {
                    fds_max = Some((v, f.fds.clone()));
                }
            }
        }

        let fds_min_s = match &fds_min {
            Some((_, s)) => s.clone(),
            None => "n/a".to_string(),
        };
        let fds_max_s = match &fds_max {
            Some((_, s)) => s.clone(),
            None => "n/a".to_string(),
        };

        let _ = writeln!(out);
        let _ = writeln!(out, "encounter {}", idx + 1);
        let _ = writeln!(out, "  frames: {}", cluster.len());
        let _ = writeln!(out, "  jd: {jd_lo:.6} .. {jd_hi:.6}");
        let _ = writeln!(out, "  fds: {fds_min_s} .. {fds_max_s}");
        let flag = if s_span.ratio() > UNVERIFIED_RATIO {
            " [unverified frame]"
        } else {
            " [range]"
        };
        let _ = writeln!(
            out,
            "  |S| km: min {:.3}  mean {:.3}  max {:.3}  (spread {:.2}x){flag}",
            s_span.min,
            s_span.mean(),
            s_span.max,
            s_span.ratio()
        );
        if let Some((jd, fds, m)) = &s_min_frame {
            let _ = writeln!(out, "  |S| min frame: JD {jd:.6}  FDS {fds}  |S| {m:.3} km");
        }
        let _ = writeln!(out, "  c1: {:.6} .. {:.6}", c1.min, c1.max);
        let _ = writeln!(out, "  c2: {:.6} .. {:.6}", c2.min, c2.max);
        let _ = writeln!(out, "  c3: {:.6} .. {:.6}", c3.min, c3.max);
    }

    let poses = match &poses_path {
        Some(path) => match fs::read_to_string(path) {
            Ok(text) => match parse_poses(&text) {
                Some(rows) => rows,
                None => {
                    eprintln!("poses not readable as frame_id,source,c1,c2,c3,residual_px: {path}");
                    exit(2);
                }
            },
            Err(e) => {
                eprintln!("poses not readable: {path}: {e}");
                exit(2);
            }
        },
        None => Vec::new(),
    };
    let mut pose_by_frame: std::collections::BTreeMap<String, Pose> =
        std::collections::BTreeMap::new();
    for pose in &poses {
        pose_by_frame.insert(pose.frame_id.clone(), pose.clone());
    }

    let mut json = String::new();
    let mut oc = String::new();
    let _ = writeln!(
        oc,
        "m10 O-C table — observed minus camera_angles reference (degrees; c3 roll)"
    );
    let holdout_rule = match holdout_every {
        Some(n) => format!("every {n}th frame per encounter (1-based position, sorted by jd)"),
        None => "none declared".to_string(),
    };
    let _ = writeln!(
        oc,
        "reference: {in_path}; poses: {}; holdout rule: {holdout_rule}",
        poses_path.as_deref().unwrap_or("absent"),
    );
    let _ = writeln!(
        oc,
        "{:<8} {:<4} {:<8} {:<5} {:>10} {:>10} {:>10} {:>12}",
        "enc", "fds", "source", "split", "oc_c1_deg", "oc_c2_deg", "oc_c3_deg", "resid_px"
    );

    for (idx, cluster) in clusters.iter().enumerate() {
        for (pos, f) in cluster.iter().enumerate() {
            let encounter = format!("M{}", idx + 1);
            let holdout = holdout_every.is_some_and(|n| (pos + 1) % n == 0);
            let split = if holdout { "holdout" } else { "fit" };
            let pose = pose_by_frame.get(&f.fds);
            let source_json = match pose {
                Some(pose) => json_string(&pose.source),
                None => "null".to_string(),
            };
            let residual_json = match pose {
                Some(pose) => format!("{:.6}", pose.residual_px),
                None => "null".to_string(),
            };
            let c1_json = match pose {
                Some(p) => format!("{:.9}", p.c1),
                None => "null".to_string(),
            };
            let c2_json = match pose {
                Some(p) => format!("{:.9}", p.c2),
                None => "null".to_string(),
            };
            let c3_json = match pose {
                Some(p) => format!("{:.9}", p.c3),
                None => "null".to_string(),
            };
            let _ = writeln!(
                json,
                "{{\"frame_id\":{},\"jd\":{:.9},\"c1\":{},\"c2\":{},\"c3\":{},\"residual_px\":{},\"source\":{},\"encounter\":{},\"split\":{}}}",
                json_string(&f.fds),
                f.jd,
                c1_json,
                c2_json,
                c3_json,
                residual_json,
                source_json,
                json_string(&encounter),
                json_string(split)
            );
            if let Some(pose) = pose {
                let oc1 = wrap_deg(pose.c1 - f.c1);
                let oc2 = wrap_deg(pose.c2 - f.c2);
                let oc3 = wrap_deg(pose.c3 - f.c3);
                let _ = writeln!(
                    oc,
                    "{:<8} {:<4} {:<8} {:<5} {:>10.6} {:>10.6} {:>10.6} {:>12.6}",
                    encounter, f.fds, pose.source, split, oc1, oc2, oc3, pose.residual_px
                );
            }
        }
    }

    let mut manifest = String::new();
    let _ = writeln!(manifest, "m10-attitude-manifest v1");
    let _ = writeln!(manifest, "reference_angles={in_path}");
    let _ = writeln!(
        manifest,
        "poses={}",
        poses_path.as_deref().unwrap_or("absent")
    );
    let _ = writeln!(
        manifest,
        "pose_rows={} (G1 {}, G2 {})",
        poses.len(),
        poses.iter().filter(|p| p.source == "G1").count(),
        poses.iter().filter(|p| p.source == "G2").count()
    );
    let holdout_manifest = match holdout_every {
        Some(n) => format!("every_{n}th_frame_per_encounter"),
        None => "none".to_string(),
    };
    let _ = writeln!(manifest, "holdout={holdout_manifest}");
    let _ = writeln!(
        manifest,
        "position=borrowed DE/SPICE; M10 radio tracking = 0"
    );
    if poses_path.is_some() {
        let _ = writeln!(
            manifest,
            "independence=G1 refined against Robinson/ASU is not independent; G2 limb is absolute in 2 DOF with roll weak"
        );
        let _ = writeln!(manifest, "shape_model=MESSENGER Global DEM v2");
        let _ = writeln!(manifest, "camera_model=ISIS 10.0.0 Mariner 10");
    } else {
        let _ = writeln!(
            manifest,
            "independence=no G1/G2 pose table; no G1 bundle adjustment or G2 limb fit performed"
        );
        let _ = writeln!(
            manifest,
            "shape_model=not applied; no G1/G2 run against the MESSENGER Global DEM v2"
        );
        let _ = writeln!(
            manifest,
            "camera_model=not applied; no G1/G2 run under ISIS 10.0.0 Mariner 10"
        );
        let _ = writeln!(
            manifest,
            "pending=no G1/G2 pose table supplied; residual_px and source stay null in the JSON"
        );
    }
    if holdout_every.is_none() {
        let _ = writeln!(
            manifest,
            "holdout_note=no hold-out declared; split is fit for every frame"
        );
    }

    print!("{out}");

    if let Some(path) = out_path
        && let Err(e) = fs::write(&path, &out)
    {
        eprintln!("output not writable: {path}: {e}");
        exit(2);
    }
    if let Some(path) = json_out
        && let Err(e) = fs::write(&path, &json)
    {
        eprintln!("json output not writable: {path}: {e}");
        exit(2);
    }
    if let Some(path) = oc_out
        && let Err(e) = fs::write(&path, &oc)
    {
        eprintln!("O-C output not writable: {path}: {e}");
        exit(2);
    }
    if let Some(path) = manifest_out
        && let Err(e) = fs::write(&path, &manifest)
    {
        eprintln!("manifest not writable: {path}: {e}");
        exit(2);
    }
}
