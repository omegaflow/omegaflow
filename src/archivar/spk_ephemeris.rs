use std::collections::HashSet;
use std::sync::Arc;

use crate::archivar::bpc::BpcFile;
use crate::archivar::ephemeris_slice::{
    Slice, chain_state6, read_container_bytes, slice_spk_bytes_for_target,
};
use crate::archivar::fk::FkFile;
use crate::archivar::gfc;
use crate::archivar::motion::{BodyEphemeris, BodyProperties};
use crate::archivar::pck;
use crate::archivar::sha256::sha256_hex;
use crate::bsp_reader::spk::SpkFile;
use crate::ephemeris::{
    J2000_EPOCH, body_table, iau_angles_from_matrix, libration_matrix, pck_id_of, spacecraft_table,
};
use crate::mat::matmul;
use crate::pck::PckBody;

pub fn body_properties_from_pck(pck: &PckBody) -> Option<BodyProperties> {
    let alpha0_deg = pck.pole_ra_deg?;
    let dalpha0_dt_deg_per_century = pck.pole_ra_rate_deg_per_century?;
    let delta0_deg = pck.pole_dec_deg?;
    let ddelta0_dt_deg_per_century = pck.pole_dec_rate_deg_per_century?;
    let w0_deg = pck.pm_deg?;
    let dw_dt_deg_per_day = pck.pm_rate_deg_per_day?;
    let radii = pck.radii_m?;
    let radius_m = radii[0];
    let radii_b = radii[1];
    let radii_c = radii[2];
    if ![
        alpha0_deg,
        dalpha0_dt_deg_per_century,
        delta0_deg,
        ddelta0_dt_deg_per_century,
        w0_deg,
        dw_dt_deg_per_day,
        radius_m,
        radii_b,
        radii_c,
    ]
    .iter()
    .all(|v| v.is_finite())
        || radius_m <= 0.0
    {
        return None;
    }
    Some(BodyProperties {
        alpha0_deg,
        dalpha0_dt_deg_per_century,
        delta0_deg,
        ddelta0_dt_deg_per_century,
        w0_deg,
        dw_dt_deg_per_day,
        radius_m,
        flattening: Some((radius_m - radii_c) / radius_m),
        gm: pck.gm_m3_s2,
        j2: pck.j2,
        j4: pck.j4,
        radii_b: Some(radii_b),
        radii_c: Some(radii_c),
        omega_g: None,
        pck: Some(Arc::new(pck.clone())),
    })
}

fn exact_body_from_spk_file(
    spk_path: &str,
    target: i32,
    props: Option<BodyProperties>,
) -> Result<BodyEphemeris, String> {
    let bytes = std::fs::read(spk_path)
        .map_err(|e| format!("pending (nicht_gemessen) — {spk_path}: {e}"))?;
    let (slices, _unsupported) = slice_spk_bytes_for_target(&bytes, target)
        .map_err(|e| format!("pending (nicht_gemessen) — {spk_path}: {e}"))?;
    if !slices.iter().any(|s| s.target == target) {
        return Err(format!(
            "pending (nicht_gemessen) — {spk_path}: target {target} carries no exact Type-2/3/20 segment"
        ));
    }
    let orientation = props
        .as_ref()
        .and_then(|p| p.pck.as_ref())
        .map(|pck| ExactOrientation {
            pck: Some(pck.clone()),
            bpc: None,
            fk: None,
            pck_id: pck_id_of(target),
        });
    Ok(BodyEphemeris {
        exact: Some(Arc::new(ExactEphemeris {
            position: ExactPosition {
                slices: Arc::new(slices),
                target,
            },
            orientation,
            source: spk_path.to_string(),
            sha256: Some(sha256_hex(&bytes)),
        })),
        props,
        medium: None,
        orbit: None,
    })
}

pub fn body_ephemeris_from_spk(
    spk_path: &str,
    spk: &SpkFile,
    target: i32,
    props: Option<BodyProperties>,
) -> Result<BodyEphemeris, String> {
    let target_types: Vec<i32> = spk
        .segments()
        .iter()
        .filter(|s| s.target == target)
        .map(|s| s.data_type)
        .collect();
    if target_types.is_empty() {
        return Err("pending (nicht_gemessen) — no target segment".to_string());
    }
    if let Some(other) = target_types
        .iter()
        .copied()
        .find(|t| !matches!(t, 2 | 3 | 20))
    {
        return Err(format!(
            "pending (nicht_gemessen) — target segment type {other} carries no exact Type-2/3/20 record"
        ));
    }
    exact_body_from_spk_file(spk_path, target, props)
}
#[derive(Clone)]
pub struct ExactPosition {
    pub slices: Arc<Vec<Slice>>,
    pub target: i32,
}

impl ExactPosition {
    pub fn state_km(&self, et: f64) -> Option<[f64; 6]> {
        chain_state6(&self.slices, self.target, et)
    }

    pub fn span_et(&self) -> Option<(f64, f64)> {
        let mut reachable = HashSet::new();
        let mut stack = vec![self.target];
        while let Some(cur) = stack.pop() {
            if !reachable.insert(cur) {
                continue;
            }
            for slice in self.slices.iter() {
                if slice.target == cur {
                    stack.push(slice.center);
                }
            }
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for slice in self.slices.iter().filter(|s| reachable.contains(&s.target)) {
            lo = lo.min(slice.start_et);
            hi = hi.max(slice.end_et);
        }
        if lo.is_finite() && hi.is_finite() && hi >= lo {
            Some((lo, hi))
        } else {
            None
        }
    }
}

#[derive(Clone)]
pub struct ExactOrientation {
    pub pck: Option<Arc<PckBody>>,
    pub bpc: Option<Arc<BpcFile>>,
    pub fk: Option<Arc<FkFile>>,
    pub pck_id: i32,
}

impl ExactOrientation {
    pub fn angles_at(&self, jd: f64) -> Option<(f64, f64, f64)> {
        let et = (jd - J2000_EPOCH) * 86_400.0;
        if let Some(bpc) = &self.bpc {
            let fk = self.fk.as_ref()?;
            for pa_frame in fk
                .frames
                .iter()
                .filter(|f| f.class == Some(2) && f.center == Some(self.pck_id))
            {
                let Some((phi, theta, psi)) = bpc.orient(pa_frame.id, 1, et) else {
                    continue;
                };
                let m_pa = libration_matrix(phi, theta, psi);
                let m_me = match fk.tkframe_child_of(&pa_frame.name) {
                    Some(child) => match fk.tkframe_rotation(child.id) {
                        Some((rot, _)) => matmul(&rot, &m_pa),
                        None => m_pa,
                    },
                    None => m_pa,
                };
                let (ra, dec, w) = iau_angles_from_matrix(m_me);
                if let Some(pck) = &self.pck
                    && let Some((_, lin_dec, _)) = crate::ephemeris::linear_orientation(pck, jd)
                    && (dec - lin_dec).abs() > 90.0
                {
                    continue;
                }
                return Some((ra, dec, w));
            }
            return None;
        }
        let pck = self.pck.as_ref()?;
        let tc = (jd - J2000_EPOCH) / 36525.0;
        Some((
            pck.pole_ra_at(tc)?,
            pck.pole_dec_at(tc)?,
            pck.pm_at(jd - J2000_EPOCH)?,
        ))
    }
}

pub fn exact_point_body(
    target: i32,
    pos_m: [f64; 3],
    start_et: f64,
    end_et: f64,
    props: Option<BodyProperties>,
) -> BodyEphemeris {
    let mid = (start_et + end_et) / 2.0;
    let radius = (end_et - start_et) / 2.0;
    let slice = Slice {
        target,
        center: 0,
        data_type: 2,
        start_et,
        end_et,
        words: vec![
            mid,
            radius,
            pos_m[0] / 1000.0,
            pos_m[1] / 1000.0,
            pos_m[2] / 1000.0,
        ],
        degree: 0,
        axes: 3,
    };
    BodyEphemeris {
        exact: Some(Arc::new(ExactEphemeris {
            position: ExactPosition {
                slices: Arc::new(vec![slice]),
                target,
            },
            orientation: None,
            source: "synthetic exact slice".to_string(),
            sha256: None,
        })),
        props,
        medium: None,
        orbit: None,
    }
}

#[derive(Clone)]
pub struct ExactEphemeris {
    pub position: ExactPosition,
    pub orientation: Option<ExactOrientation>,
    pub source: String,
    pub sha256: Option<String>,
}

impl ExactEphemeris {
    pub fn target(&self) -> i32 {
        self.position.target
    }

    pub fn state_ssb_m(&self, tdb: f64) -> Option<[f64; 6]> {
        let s = self.position.state_km(tdb)?;
        Some([
            s[0] * 1000.0,
            s[1] * 1000.0,
            s[2] * 1000.0,
            s[3] * 1000.0,
            s[4] * 1000.0,
            s[5] * 1000.0,
        ])
    }

    pub fn orientation_angles(&self, jd: f64) -> Option<(f64, f64, f64)> {
        self.orientation.as_ref()?.angles_at(jd)
    }

    pub fn span_et(&self) -> Option<(f64, f64)> {
        self.position.span_et()
    }

    pub fn slice_count(&self) -> usize {
        self.position.slices.len()
    }
}

#[derive(Clone, Default)]
pub struct ExactKernelPaths {
    pub pck: Option<String>,
    pub gm: Option<String>,
    pub bpc: Option<String>,
    pub fk: Option<String>,
    pub gfc: Option<String>,
    pub sha256: Option<String>,
    pub target: Option<i32>,
}

impl ExactKernelPaths {
    pub fn from_args(args: &[String]) -> Self {
        fn arg(args: &[String], name: &str) -> Option<String> {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        }
        Self {
            pck: arg(args, "--pck"),
            gm: arg(args, "--gm-pck").or_else(|| arg(args, "--gm")),
            bpc: arg(args, "--bpc"),
            fk: arg(args, "--fk"),
            gfc: arg(args, "--gfc"),
            sha256: arg(args, "--sha256"),
            target: arg(args, "--target").and_then(|v| v.parse().ok()),
        }
    }
}

pub fn normalized_body_name(name: &str) -> String {
    let file = std::path::Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let mut s = file.to_ascii_lowercase();
    for ext in [".slice", ".bsp", ".spk", ".bin"] {
        if let Some(stripped) = s.strip_suffix(ext) {
            s = stripped.to_string();
            break;
        }
    }
    if let Some(rest) = s.strip_prefix("ephemeris_") {
        s = rest.to_string();
    }
    for prefix in [
        "de440s_",
        "de440_",
        "de441_",
        "de442s_",
        "de442_",
        "inpop19a_",
        "inpop_",
        "epm2021_",
        "epm_",
        "petrel19_",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
        }
    }
    for suffix in ["_official", "_renewed", "_postflight", "_recon"] {
        if let Some(rest) = s.strip_suffix(suffix) {
            s = rest.to_string();
        }
    }
    s
}

pub fn naif_candidates_for_name(name: &str) -> Vec<i32> {
    let base = normalized_body_name(name);
    let aliases: &[(&str, i32)] = &[
        ("galileo", -77),
        ("galileo_daily", -77),
        ("galileo_e1", -77),
        ("galileo_e2", -77),
        ("pioneer10", -23),
        ("pioneer10_daily", -23),
        ("pioneer11", -24),
        ("pioneer11_daily", -24),
        ("voyager1", -31),
        ("voyager1_daily", -31),
        ("voyager1_jupiter", -31),
        ("voyager1_saturn", -31),
        ("voyager2", -32),
        ("voyager2_daily", -32),
        ("voyager2_jupiter", -32),
        ("voyager2_saturn", -32),
        ("voyager2_uranus", -32),
        ("voyager2_neptune", -32),
        ("new_horizons", -98),
        ("new_horizons_daily", -98),
        ("new_horizons_long", -98),
        ("juno", -61),
        ("jwst", -170),
        ("cassini", -82),
        ("rosetta", -226),
        ("messenger", -236),
        ("near", -93),
        ("iss", -125544),
        ("parker_solar_probe", -96),
        ("solar_orbiter", -144),
        ("europa_clipper", -159),
        ("juice", -28),
        ("juice_cog", -28000),
        ("mariner10", -76),
        ("neptune_c", 899),
        ("uranus_c", 799),
        ("mars_bary", 4),
        ("jupiter_bary", 5),
        ("saturn_bary", 6),
        ("uranus_bary", 7),
        ("neptune_bary", 8),
        ("mercury_bary", 1),
        ("venus_bary", 2),
    ];
    for (alias, id) in aliases {
        if base == *alias {
            return vec![*id];
        }
    }
    let mut stem = base.as_str();
    for suffix in ["_daily", "_long"] {
        if let Some(stripped) = stem.strip_suffix(suffix) {
            stem = stripped;
        }
    }
    if stem != base {
        let nested = naif_candidates_for_name(stem);
        if !nested.is_empty() {
            return nested;
        }
    }
    let table = body_table();
    let mut ids: Vec<i32> = table
        .iter()
        .filter(|(_, b)| b.name == base)
        .map(|(id, _)| *id)
        .collect();
    ids.sort_unstable();
    if !ids.is_empty() {
        return ids;
    }
    let spacecraft = spacecraft_table();
    let mut ids: Vec<i32> = spacecraft
        .iter()
        .filter(|(_, b)| b.name == base)
        .map(|(id, _)| *id)
        .collect();
    ids.sort_unstable();
    ids
}

fn slice_top_targets(slices: &[Slice]) -> Vec<i32> {
    let centers: HashSet<i32> = slices.iter().map(|s| s.center).collect();
    let mut tops: Vec<i32> = Vec::new();
    for slice in slices {
        if !centers.contains(&slice.target) && !tops.contains(&slice.target) {
            tops.push(slice.target);
        }
    }
    tops
}

pub fn resolve_target_from_slices(slices: &[Slice], body_name: &str) -> Result<i32, String> {
    let tops = slice_top_targets(slices);
    if tops.len() == 1 {
        return Ok(tops[0]);
    }
    let candidates = naif_candidates_for_name(body_name);
    let matches: Vec<i32> = candidates
        .iter()
        .copied()
        .filter(|id| slices.iter().any(|s| s.target == *id))
        .collect();
    if let Some(id) = matches.iter().find(|id| tops.contains(id)) {
        return Ok(*id);
    }
    if let Some(id) = matches.first() {
        return Ok(*id);
    }
    if tops.len() > 1 {
        return Err(format!(
            "EPHS container carries {} top targets {tops:?}; name '{body_name}' names none",
            tops.len()
        ));
    }
    Err(format!(
        "EPHS container carries no target for name '{body_name}'"
    ))
}

pub fn resolve_target_from_spk(spk: &SpkFile, body_name: &str) -> Result<i32, String> {
    let present: HashSet<i32> = spk.segments().iter().map(|s| s.target).collect();
    let candidates = naif_candidates_for_name(body_name);
    if let Some(id) = candidates.iter().find(|id| present.contains(id)) {
        return Ok(*id);
    }
    let distinct: Vec<i32> = {
        let mut v: Vec<i32> = present.into_iter().collect();
        v.sort_unstable();
        v
    };
    if distinct.len() == 1 {
        return Ok(distinct[0]);
    }
    Err(format!(
        "target for '{body_name}' pending (nicht_gemessen) in SPK; candidates {candidates:?}, present {distinct:?}"
    ))
}

fn body_properties_from_pck_exact(pck_body: &PckBody) -> Option<BodyProperties> {
    let alpha0_deg = pck_body.pole_ra_deg?;
    let dalpha0_dt_deg_per_century = pck_body.pole_ra_rate_deg_per_century?;
    let delta0_deg = pck_body.pole_dec_deg?;
    let ddelta0_dt_deg_per_century = pck_body.pole_dec_rate_deg_per_century?;
    let w0_deg = pck_body.pm_deg?;
    let dw_dt_deg_per_day = pck_body.pm_rate_deg_per_day?;
    let radii = pck_body.radii_m?;
    let radius_m = radii[0];
    if ![
        alpha0_deg,
        dalpha0_dt_deg_per_century,
        delta0_deg,
        ddelta0_dt_deg_per_century,
        w0_deg,
        dw_dt_deg_per_day,
        radius_m,
        radii[1],
        radii[2],
    ]
    .iter()
    .all(|v| v.is_finite())
        || radius_m <= 0.0
    {
        return None;
    }
    Some(BodyProperties {
        alpha0_deg,
        dalpha0_dt_deg_per_century,
        delta0_deg,
        ddelta0_dt_deg_per_century,
        w0_deg,
        dw_dt_deg_per_day,
        radius_m,
        flattening: Some((radius_m - radii[2]) / radius_m),
        gm: pck_body.gm_m3_s2,
        j2: pck_body.j2,
        j4: pck_body.j4,
        radii_b: Some(radii[1]),
        radii_c: Some(radii[2]),
        omega_g: None,
        pck: Some(Arc::new(pck_body.clone())),
    })
}

fn build_orientation(
    paths: &ExactKernelPaths,
    target: i32,
) -> Result<(Option<BodyProperties>, Option<ExactOrientation>), String> {
    let pck_text = match &paths.pck {
        Some(path) => {
            Some(std::fs::read_to_string(path).map_err(|e| format!("PCK {path} reads void: {e}"))?)
        }
        None => None,
    };
    let gm_text = match &paths.gm {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .map_err(|e| format!("GM kernel {path} reads void: {e}"))?,
        ),
        None => None,
    };
    let embedded_pck = if pck_text.is_none() && gm_text.is_none() {
        Some(include_str!("kernels/pck00011.tpc"))
    } else {
        None
    };
    let bodies = pck::parse(gm_text.as_deref(), pck_text.as_deref().or(embedded_pck));
    let pck_id = pck_id_of(target);
    let pck_body = bodies.get(&pck_id).cloned();
    let mut props = pck_body.as_ref().and_then(body_properties_from_pck_exact);
    if let Some(path) = &paths.gfc {
        let bytes = std::fs::read(path).map_err(|e| format!("GFC {path} reads void: {e}"))?;
        let (head, _) = gfc::parse_head(&bytes)
            .ok_or_else(|| format!("GFC {path} carries no gravity-field head"))?;
        if let Some(p) = props.as_mut() {
            p.gm = Some(head.gm_m3_s2);
            let mut c20 = None;
            let mut c40 = None;
            for raw in bytes.split(|&b| b == b'\n') {
                let Ok(line) = std::str::from_utf8(raw) else {
                    continue;
                };
                let t: Vec<&str> = line.split_whitespace().collect();
                if t.len() < 5 || (t[0] != "gfc" && t[0] != "gfct") {
                    continue;
                }
                let (Ok(n), Ok(m)) = (t[1].parse::<u32>(), t[2].parse::<u32>()) else {
                    continue;
                };
                let Ok(c) = t[3].replace(['D', 'd'], "E").parse::<f64>() else {
                    continue;
                };
                if (n, m) == (2, 0) {
                    c20 = Some(c);
                } else if (n, m) == (4, 0) {
                    c40 = Some(c);
                }
            }
            if let Some(c) = c20 {
                p.j2 = Some(-5.0_f64.sqrt() * c);
            }
            if let Some(c) = c40 {
                p.j4 = Some(-3.0 * c);
            }
        }
    }
    let bpc = match &paths.bpc {
        Some(path) => Some(Arc::new(
            BpcFile::open(path).map_err(|e| format!("BPC {path} reads void: {e}"))?,
        )),
        None => None,
    };
    let fk = match &paths.fk {
        Some(path) => {
            let text =
                std::fs::read_to_string(path).map_err(|e| format!("FK {path} reads void: {e}"))?;
            Some(Arc::new(FkFile::parse(&text)))
        }
        None => None,
    };
    let orientation = if pck_body.is_some() || bpc.is_some() || fk.is_some() {
        Some(ExactOrientation {
            pck: pck_body.map(Arc::new),
            bpc,
            fk,
            pck_id,
        })
    } else {
        None
    };
    Ok((props, orientation))
}

fn build_exact_body(
    slices: Vec<Slice>,
    target: i32,
    paths: &ExactKernelPaths,
    source: &str,
    digest: Option<String>,
) -> Result<BodyEphemeris, String> {
    if slices.is_empty() {
        return Err(format!(
            "{source}: no exact Type-2/3/20 record for target {target}"
        ));
    }
    let (props, orientation) = build_orientation(paths, target)?;
    Ok(BodyEphemeris {
        exact: Some(Arc::new(ExactEphemeris {
            position: ExactPosition {
                slices: Arc::new(slices),
                target,
            },
            orientation,
            source: source.to_string(),
            sha256: digest,
        })),
        props,
        medium: None,
        orbit: None,
    })
}

pub fn parse_exact_ephemeris_bytes_with(
    bytes: &[u8],
    body_name: &str,
    paths: &ExactKernelPaths,
    source: &str,
) -> Result<BodyEphemeris, String> {
    let digest = Some(sha256_hex(bytes));
    if let Some(expected) = &paths.sha256
        && digest.as_deref() != Some(expected.as_str())
    {
        return Err(format!(
            "{source}: sha256 {} weicht ab von {expected}",
            digest.as_deref().unwrap_or("")
        ));
    }
    if bytes.len() >= 2 && bytes[0] == 0xCF && bytes[1] == 0x86 {
        return Err(format!(
            "{source}: legacy fit container (0xCF 0x86) rejected — pass an EPHS .slice or a raw SPK kernel"
        ));
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"EPHS" {
        let slices = read_container_bytes(bytes)
            .map_err(|e| format!("{source}: EPHS container reads void: {e}"))?;
        let target = match paths.target {
            Some(t) => t,
            None => resolve_target_from_slices(&slices, body_name)?,
        };
        if !slices.iter().any(|s| s.target == target) {
            return Err(format!(
                "{source}: EPHS container carries no segment for target {target}"
            ));
        }
        return build_exact_body(slices, target, paths, source, digest);
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"DAF/SPK " {
        let spk = SpkFile::from_bytes(bytes.to_vec())
            .map_err(|e| format!("{source}: SPK reads void: {e}"))?;
        let target = match paths.target {
            Some(t) => t,
            None => resolve_target_from_spk(&spk, body_name)?,
        };
        let (slices, _unsupported) = slice_spk_bytes_for_target(bytes, target)
            .map_err(|e| format!("{source}: SPK segments read void: {e}"))?;
        return build_exact_body(slices, target, paths, source, digest);
    }
    Err(format!(
        "{source}: unsupported ephemeris container — neither raw SPK (DAF/SPK) nor EPHS slice"
    ))
}

pub fn parse_exact_ephemeris_bytes(bytes: &[u8], body_name: &str) -> Result<BodyEphemeris, String> {
    parse_exact_ephemeris_bytes_with(
        bytes,
        body_name,
        &ExactKernelPaths::default(),
        "ephemeris bytes",
    )
}

pub fn load_exact_ephemeris_path(
    path: &str,
    body_name: &str,
    paths: &ExactKernelPaths,
) -> Result<BodyEphemeris, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path} reads void: {e}"))?;
    parse_exact_ephemeris_bytes_with(&bytes, body_name, paths, path)
}

pub fn load_exact_ephemeris(path: &str, body_name: &str) -> Result<BodyEphemeris, String> {
    load_exact_ephemeris_path(path, body_name, &ExactKernelPaths::default())
}

pub fn load_exact_ephemeris_paths(
    paths: &[String],
    body_name: &str,
    kernels: &ExactKernelPaths,
) -> Result<BodyEphemeris, String> {
    if paths.is_empty() {
        return Err("no ephemeris input named".to_string());
    }
    let mut epaths: Vec<(String, Vec<u8>)> = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = std::fs::read(path).map_err(|e| format!("{path} reads void: {e}"))?;
        if bytes.len() >= 2 && bytes[0] == 0xCF && bytes[1] == 0x86 {
            return Err(format!(
                "{path}: legacy fit container (0xCF 0x86) rejected — pass an EPHS .slice or a raw SPK kernel"
            ));
        }
        epaths.push((path.clone(), bytes));
    }
    if let Some(expected) = &kernels.sha256
        && epaths.len() == 1
    {
        let actual = sha256_hex(&epaths[0].1);
        if actual != *expected {
            return Err(format!(
                "{}: sha256 {actual} weicht ab von {expected}",
                epaths[0].0
            ));
        }
    }
    let mut slices: Vec<Slice> = Vec::new();
    let mut spk_bytes: Vec<(String, Vec<u8>)> = Vec::new();
    for (path, bytes) in epaths.iter() {
        if bytes.len() >= 4 && &bytes[0..4] == b"EPHS" {
            let mut part = read_container_bytes(bytes)
                .map_err(|e| format!("{path}: EPHS container reads void: {e}"))?;
            slices.append(&mut part);
        } else if bytes.len() >= 8 && &bytes[0..8] == b"DAF/SPK " {
            spk_bytes.push((path.clone(), bytes.clone()));
        } else {
            return Err(format!(
                "{path}: unsupported ephemeris container — neither raw SPK (DAF/SPK) nor EPHS slice"
            ));
        }
    }
    if spk_bytes.is_empty() {
        let target = match kernels.target {
            Some(t) => t,
            None => resolve_target_from_slices(&slices, body_name)?,
        };
        if !slices.iter().any(|s| s.target == target) {
            return Err(format!(
                "no EPHS container carries a segment for target {target}"
            ));
        }
        let digest = if epaths.len() == 1 {
            Some(sha256_hex(&epaths[0].1))
        } else {
            None
        };
        return build_exact_body(slices, target, kernels, "exact inputs", digest);
    }
    let mut parsed_spk = Vec::new();
    let mut present = HashSet::new();
    for (path, bytes) in spk_bytes.iter() {
        let spk = SpkFile::from_bytes(bytes.clone())
            .map_err(|e| format!("{path}: SPK reads void: {e}"))?;
        for seg in spk.segments() {
            present.insert(seg.target);
        }
        parsed_spk.push((path.clone(), bytes.clone(), spk));
    }
    let target = match kernels.target {
        Some(t) => t,
        None => {
            let candidates = naif_candidates_for_name(body_name);
            if let Some(id) = candidates.iter().find(|id| present.contains(id)) {
                *id
            } else {
                let distinct: Vec<i32> = {
                    let mut v: Vec<i32> = present.iter().copied().collect();
                    v.sort_unstable();
                    v
                };
                if distinct.len() == 1 {
                    distinct[0]
                } else {
                    return Err(format!(
                        "target for '{body_name}' pending (nicht_gemessen) in SPK inputs; candidates {candidates:?}, present {distinct:?}"
                    ));
                }
            }
        }
    };
    let mut reachable = HashSet::new();
    let mut stack = vec![target];
    while let Some(cur) = stack.pop() {
        if !reachable.insert(cur) {
            continue;
        }
        if cur == 0 {
            continue;
        }
        for (_, _, spk) in &parsed_spk {
            for seg in spk.segments() {
                if seg.target == cur {
                    stack.push(seg.center);
                }
            }
        }
    }
    for (path, bytes, _) in &parsed_spk {
        let (mut part, _) =
            crate::archivar::ephemeris_slice::slice_spk_bytes_for_target_set(bytes, &reachable)
                .map_err(|e| format!("{path}: SPK segments read void: {e}"))?;
        slices.append(&mut part);
    }
    if !slices.iter().any(|s| s.target == target) {
        return Err(format!(
            "SPK inputs carry no exact Type-2/3 segment for target {target}"
        ));
    }
    let digest = if epaths.len() == 1 {
        Some(sha256_hex(&epaths[0].1))
    } else {
        None
    };
    build_exact_body(slices, target, kernels, "exact inputs", digest)
}
pub fn parse_exact_ephemeris_named(data: &[u8], body_name: &str) -> Option<BodyEphemeris> {
    match parse_exact_ephemeris_bytes(data, body_name) {
        Ok(eph) => Some(eph),
        Err(reason) => {
            eprintln!("exact ephemeris rejected: {reason}");
            None
        }
    }
}

pub fn parse_exact_ephemeris(data: &[u8]) -> Option<BodyEphemeris> {
    match parse_exact_ephemeris_bytes(data, "") {
        Ok(eph) => Some(eph),
        Err(reason) => {
            eprintln!("exact ephemeris rejected: {reason}");
            None
        }
    }
}

pub fn exact_ephemeris_coverage_jd(eph: &BodyEphemeris) -> Option<(f64, f64)> {
    let exact = eph.exact.as_ref()?;
    let (lo, hi) = exact.span_et()?;
    Some((lo / 86_400.0 + J2000_EPOCH, hi / 86_400.0 + J2000_EPOCH))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archivar::bsp_reader::daf::{DOUBLE_BYTES, RECORD_BYTES};
    use crate::archivar::motion::{
        body_barycenter_position, body_barycenter_velocity, orientation_angles_at,
    };

    type SyntheticSeg = (i32, i32, i32, f64, f64, Vec<f64>);

    fn synthetic_spk(segs: &[SyntheticSeg]) -> Vec<u8> {
        let data_start = 3 * (RECORD_BYTES as u32) / (DOUBLE_BYTES as u32) + 1;
        let summary_size = 2 * DOUBLE_BYTES + 6 * 4;
        let mut addrs = Vec::new();
        let mut cursor = data_start;
        for (_, _, _, _, _, words) in segs {
            let start = cursor;
            let end = start + words.len() as u32 - 1;
            addrs.push((start, end));
            cursor = end + 1;
        }
        let end_addr = cursor - 1;
        let mut buf = vec![0u8; (end_addr as usize) * DOUBLE_BYTES];
        buf[0..8].copy_from_slice(b"DAF/SPK ");
        buf[8..12].copy_from_slice(&2u32.to_le_bytes());
        buf[12..16].copy_from_slice(&6u32.to_le_bytes());
        buf[76..80].copy_from_slice(&2u32.to_le_bytes());
        buf[88..96].copy_from_slice(b"LTL-IEEE");
        let sum_rec = RECORD_BYTES;
        let nsum = segs.len() as f64;
        buf[sum_rec + 16..sum_rec + 24].copy_from_slice(&nsum.to_le_bytes());
        for (i, (target, center, data_type, start_et, end_et, _)) in segs.iter().enumerate() {
            let soff = sum_rec + 24 + i * summary_size;
            buf[soff..soff + 8].copy_from_slice(&start_et.to_le_bytes());
            buf[soff + 8..soff + 16].copy_from_slice(&end_et.to_le_bytes());
            let (sa, ea) = addrs[i];
            let ints: [i32; 6] = [*target, *center, 1, *data_type, sa as i32, ea as i32];
            for (k, v) in ints.iter().enumerate() {
                let off = soff + 16 + k * 4;
                buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        let name_rec = 2 * RECORD_BYTES;
        for i in 0..segs.len() {
            let noff = name_rec + i * summary_size;
            let name = format!("S{i}");
            buf[noff..noff + name.len()].copy_from_slice(name.as_bytes());
        }
        for (i, (_, _, _, _, _, words)) in segs.iter().enumerate() {
            let (sa, _) = addrs[i];
            let base = (sa as usize - 1) * DOUBLE_BYTES;
            for (k, word) in words.iter().enumerate() {
                let off = base + k * DOUBLE_BYTES;
                buf[off..off + DOUBLE_BYTES].copy_from_slice(&word.to_le_bytes());
            }
        }
        buf
    }

    #[test]
    fn fit_container_is_rejected_not_reinterpreted() {
        let bytes = [0xCF_u8, 0x86, 0x02, 0x00, 0, 0, 0, 0];
        let err = match parse_exact_ephemeris_bytes(&bytes, "earth") {
            Ok(_) => panic!("legacy fit container must be rejected"),
            Err(err) => err,
        };
        assert!(err.contains("legacy fit container"), "{err}");
    }

    #[test]
    fn raw_spk_type2_and_type3_chain_evaluates_exactly_inside_and_pending_outside() {
        let type2 = vec![5.0, 5.0, 1.0, 0.0, 0.0, 0.0, 10.0, 5.0, 1.0];
        let type3 = vec![5.0, 5.0, 10.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 10.0, 8.0, 1.0];
        let bytes = synthetic_spk(&[
            (301, 399, 2, 0.0, 10.0, type2),
            (399, 0, 3, 0.0, 10.0, type3),
        ]);
        let eph = parse_exact_ephemeris_bytes(&bytes, "moon").expect("raw Type-2/3 chain loads");
        let mut map = std::collections::HashMap::new();
        map.insert("moon".to_string(), eph);
        let p = body_barycenter_position("moon", 5.0, &map).expect("inside the segment span");
        assert!((p[0] - 11_000.0).abs() < 1e-9, "position x {p:?}");
        let v = body_barycenter_velocity("moon", 5.0, &map).expect("velocity inside the span");
        assert!((v[0] - 500.0).abs() < 1e-9, "velocity x {v:?}");
        assert!(body_barycenter_position("moon", 10.001, &map).is_none());
        assert!(body_barycenter_position("moon", -0.001, &map).is_none());
    }

    #[test]
    fn raw_spk_type3_alone_keeps_its_stored_velocity() {
        let type3 = vec![5.0, 5.0, 10.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 10.0, 8.0, 1.0];
        let bytes = synthetic_spk(&[(399, 0, 3, 0.0, 10.0, type3)]);
        let eph = parse_exact_ephemeris_bytes(&bytes, "earth").expect("Type 3 alone loads");
        let exact = eph.exact.as_ref().expect("exact source");
        let state = exact.position.state_km(5.0).expect("inside span");
        assert!((state[0] - 10.0).abs() < 1e-14);
        assert!((state[3] - 0.5).abs() < 1e-14);
        assert!(exact.position.state_km(10.0001).is_none());
    }

    #[test]
    fn pck_nut_prec_terms_are_evaluated_not_replaced_by_the_linear_series() {
        let bodies = pck::parse(None, Some(include_str!("kernels/pck00011.tpc")));
        let moon = bodies.get(&301).expect("moon in bundled raw PCK").clone();
        let orientation = ExactOrientation {
            pck: Some(Arc::new(moon.clone())),
            bpc: None,
            fk: None,
            pck_id: 301,
        };
        let jd = J2000_EPOCH + 1000.0;
        let exact = orientation
            .angles_at(jd)
            .expect("raw PCK has no finite interval");
        let linear = crate::ephemeris::linear_orientation(&moon, jd).expect("linear series");
        assert!((exact.0 - moon.pole_ra_at((jd - J2000_EPOCH) / 36525.0).unwrap()).abs() < 1e-12);
        assert!((exact.1 - moon.pole_dec_at((jd - J2000_EPOCH) / 36525.0).unwrap()).abs() < 1e-12);
        assert!(
            (exact.0 - linear.0).abs() > 1e-6,
            "NUT_PREC RA terms are not the linear series"
        );
        let props = body_properties_from_pck_exact(&moon).expect("moon props");
        let via_props = orientation_angles_at(&props, jd).expect("props carry the PCK pointer");
        assert!((via_props.0 - exact.0).abs() < 1e-12);
    }

    #[test]
    fn bpc_fixture_is_exact_inside_and_pending_outside_without_kernel_fallback() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/moon_pa_de440_200625.bpc"
        );
        let bpc = BpcFile::open(path).expect("fixture bpc");
        let fk_text = "\\begindata\n\
FRAME_MOON_PA_DE440           = 31008\n\
FRAME_31008_NAME              = 'MOON_PA_DE440'\n\
FRAME_31008_CLASS             = 2\n\
FRAME_31008_CLASS_ID          = 31008\n\
FRAME_31008_CENTER            = 301\n";
        let fk = FkFile::parse(fk_text);
        let bodies = pck::parse(None, Some(include_str!("kernels/pck00011.tpc")));
        let moon = bodies.get(&301).expect("moon pck").clone();
        let orientation = ExactOrientation {
            pck: Some(Arc::new(moon)),
            bpc: Some(Arc::new(bpc)),
            fk: Some(Arc::new(fk)),
            pck_id: 301,
        };
        assert!(orientation.angles_at(J2000_EPOCH).is_some());
        let outside = J2000_EPOCH - 100_000_000.0;
        assert!(
            orientation.angles_at(outside).is_none(),
            "outside the BPC interval the orientation stays pending (teil_datensatz), even with the PCK present"
        );
    }

    #[test]
    fn embedded_raw_pck_supplies_props_and_exact_orientation_for_earth() {
        let (props, orientation) =
            build_orientation(&ExactKernelPaths::default(), 399).expect("embedded raw PCK");
        assert!(props.is_some());
        assert!(orientation.is_some());
        let angles = orientation.unwrap().angles_at(J2000_EPOCH).unwrap();
        let earth = pck::parse(None, Some(include_str!("kernels/pck00011.tpc")))
            .get(&399)
            .unwrap()
            .clone();
        assert!((angles.1 - earth.pole_dec_at(0.0).unwrap()).abs() < 1e-12);
    }
    #[test]
    fn exact_ephemeris_matches_the_jpl_horizons_de441_uranus_vector() {
        let tsv = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/archivar/fixtures/planet_positions.tsv"
        ))
        .expect("Horizons golden TSV");
        let mut wanted = None;
        for line in tsv.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() >= 12 && f[1] == "7" && f[2] == "Horizons DE441" {
                wanted = Some((
                    f[3].parse::<f64>().expect("jd"),
                    [f[4].parse::<f64>().expect("x") * 1000.0, f5(&f), f6(&f)],
                    f[10].parse::<f64>().expect("tol") * 1000.0,
                ));
            }
        }
        fn f5(f: &[&str]) -> f64 {
            f[5].parse::<f64>().expect("y") * 1000.0
        }
        fn f6(f: &[&str]) -> f64 {
            f[6].parse::<f64>().expect("z") * 1000.0
        }
        let (jd, expected_m, tol_m) = wanted.expect("Uranus Horizons row");
        let et = (jd - J2000_EPOCH) * 86_400.0;
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/archivar/fixtures/ephemeris_de440s_uranus_bary.slice"
        );
        let bytes = std::fs::read(path).expect("EPHS fixture slice");
        let by_path = load_exact_ephemeris_path(path, "uranus_bary", &ExactKernelPaths::default())
            .expect("load path");
        let by_bytes = parse_exact_ephemeris_bytes(&bytes, "uranus_bary").expect("parse bytes");
        let by_paths = load_exact_ephemeris_paths(
            &[path.to_string()],
            "uranus_bary",
            &ExactKernelPaths::default(),
        )
        .expect("load paths");
        let by_named = parse_exact_ephemeris_named(&bytes, "uranus_bary").expect("parse named");
        let by_plain = parse_exact_ephemeris(&bytes).expect("parse unnamed");
        for eph in [&by_path, &by_bytes, &by_paths, &by_named, &by_plain] {
            let got = eph
                .exact
                .as_ref()
                .expect("exact")
                .state_ssb_m(et)
                .expect("state in span");
            let sep = ((got[0] - expected_m[0]).powi(2)
                + (got[1] - expected_m[1]).powi(2)
                + (got[2] - expected_m[2]).powi(2))
            .sqrt();
            assert!(
                sep <= tol_m,
                "Uranus Horizons separation {sep} m > {tol_m} m"
            );
            let _ = exact_ephemeris_coverage_jd(eph).expect("coverage");
        }
        let point = exact_point_body(
            7,
            expected_m,
            et - 10.0 * 86_400.0,
            et + 10.0 * 86_400.0,
            None,
        );
        let got = point
            .exact
            .as_ref()
            .expect("exact")
            .state_ssb_m(et)
            .expect("point state");
        let sep = ((got[0] - expected_m[0]).powi(2)
            + (got[1] - expected_m[1]).powi(2)
            + (got[2] - expected_m[2]).powi(2))
        .sqrt();
        assert!(sep <= 1.0, "exact_point_body drift {sep} m");
    }
}
