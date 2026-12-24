use std::collections::{HashMap, HashSet};

use crate::archivar::motion::chebyshev_eval_slice;
use crate::bpc::BpcFile;
use crate::bsp_reader::spk::SpkFile;
use crate::fk::FkFile;
use crate::least_squares::solve_normal_equations;
use crate::mat::matmul;
use crate::pck::PckBody;

pub const CHEBYSHEV_DEGREE: usize = 17;
pub const NUT_DEGREE: usize = 11;
pub const GRANULE_DAYS: f64 = 32.0;
pub const ASTEROID_GRANULE_DAYS: f64 = 256.0;
pub const N_SAMPLES: usize = 25;
pub const GRANULE_FIT_TOLERANCE_M: f64 = 0.1;
pub const J2000_EPOCH: f64 = 2451545.0;
pub const MAGIC_HEADER: [u8; 4] = [0xCF, 0x86, 0x02, 0x00];
const NAIF_ID_TABLE: &str = include_str!("kernels/naif_body_ids.tsv");
const NAIF_SPACECRAFT_ID_TABLE: &str = include_str!("kernels/naif_spacecraft_ids.tsv");

pub struct BodyId {
    pub name: String,
    pub parent: Option<i32>,
}

pub fn body_of_ephemeris_asset(asset: &str) -> Option<String> {
    let stem = std::path::Path::new(asset).file_stem()?.to_str()?;
    Some(stem.strip_prefix("ephemeris_").unwrap_or(stem).to_string())
}

pub fn body_table() -> HashMap<i32, BodyId> {
    let mut table = HashMap::new();
    for line in NAIF_ID_TABLE.lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let id: i32 = match parts.next().and_then(|p| p.parse().ok()) {
            Some(id) => id,
            None => continue,
        };
        let name = match parts.next() {
            Some(n) => n.to_string(),
            None => continue,
        };
        let parent = parts.next().and_then(|p| p.parse().ok());
        table.insert(id, BodyId { name, parent });
    }
    table
}

pub fn spacecraft_table() -> HashMap<i32, BodyId> {
    let mut table = HashMap::new();
    for line in NAIF_SPACECRAFT_ID_TABLE.lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let id: i32 = match parts.next().and_then(|p| p.parse().ok()) {
            Some(id) => id,
            None => continue,
        };
        let name = match parts.next() {
            Some(n) => n.to_string(),
            None => continue,
        };
        let parent = parts.next().and_then(|p| p.parse().ok());
        table.insert(id, BodyId { name, parent });
    }
    table
}

pub fn pck_id_of(target: i32) -> i32 {
    match target {
        1 => 199,
        2 => 299,
        4 => 499,
        5 => 599,
        6 => 699,
        7 => 799,
        8 => 899,
        9 => 999,
        other => other,
    }
}

pub fn chebyshev_nodes(n: usize) -> Vec<f64> {
    let mut nodes = Vec::with_capacity(n);
    for k in 0..n {
        nodes.push(((std::f64::consts::PI * (n as f64 - k as f64 - 0.5)) / n as f64).cos());
    }
    nodes
}

pub fn chebyshev_polys(n: usize, x: f64) -> Vec<f64> {
    let mut t = vec![1.0, x];
    for k in 2..n {
        let next = 2.0 * x * t[k - 1] - t[k - 2];
        t.push(next);
    }
    t.truncate(n);
    t
}

pub fn chebyshev_fit(
    samples: &[(f64, f64, f64)],
    degree: usize,
) -> Option<(Vec<f64>, Vec<f64>, Vec<f64>)> {
    let m = samples.len();
    if m < degree + 1 {
        return None;
    }
    let nodes = chebyshev_nodes(m);
    let mut a = vec![vec![0.0; degree + 1]; m];
    for (i, node) in nodes.iter().enumerate().take(m) {
        let polys = chebyshev_polys(degree + 1, *node);
        a[i].copy_from_slice(&polys);
    }
    let mut ata = vec![vec![0.0; degree + 1]; degree + 1];
    for ai in a.iter().take(m) {
        for j in 0..=degree {
            for k in 0..=degree {
                ata[j][k] += ai[j] * ai[k];
            }
        }
    }
    let inv_m = 1.0 / m as f64;
    let mut mx = 0.0;
    let mut my = 0.0;
    let mut mz = 0.0;
    for s in samples {
        mx += s.0;
        my += s.1;
        mz += s.2;
    }
    mx *= inv_m;
    my *= inv_m;
    mz *= inv_m;
    let mut atx = vec![0.0; degree + 1];
    let mut aty = vec![0.0; degree + 1];
    let mut atz = vec![0.0; degree + 1];
    for i in 0..m {
        for j in 0..=degree {
            atx[j] += a[i][j] * (samples[i].0 - mx);
            aty[j] += a[i][j] * (samples[i].1 - my);
            atz[j] += a[i][j] * (samples[i].2 - mz);
        }
    }
    let (mut cx, mut cy, mut cz) = solve_normal_equations(&ata, &atx, &aty, &atz)?;
    cx[0] += mx;
    cy[0] += my;
    cz[0] += mz;
    Some((cx, cy, cz))
}

pub fn state_ssb_multi(kernels: &[SpkFile], target: i32, et: f64) -> Option<[f64; 6]> {
    let mut visited = HashSet::new();
    visited.insert(target);
    resolve_to_ssb(kernels, target, et, &visited, 0)
}

fn resolve_to_ssb(
    kernels: &[SpkFile],
    cur: i32,
    et: f64,
    visited: &HashSet<i32>,
    depth: usize,
) -> Option<[f64; 6]> {
    if cur == 0 {
        return Some([0.0; 6]);
    }
    if depth >= 32 {
        return None;
    }
    if let Some(s) = state_wrt(kernels, cur, 0, et) {
        return Some(s);
    }
    let mut candidates: Vec<i32> = Vec::new();
    for spk in kernels {
        for seg in spk.segments() {
            if seg.target == cur
                && matches!(seg.data_type, 1 | 2 | 3 | 9 | 13 | 20)
                && et >= seg.start_et
                && et <= seg.end_et
                && !candidates.contains(&seg.center)
            {
                candidates.push(seg.center);
            }
        }
    }
    for c in candidates {
        if visited.contains(&c) {
            continue;
        }
        let delta = match state_wrt(kernels, cur, c, et) {
            Some(d) => d,
            None => continue,
        };
        let mut next_visited = visited.clone();
        next_visited.insert(c);
        if let Some(rest) = resolve_to_ssb(kernels, c, et, &next_visited, depth + 1) {
            return Some(add_state(delta, rest));
        }
    }
    None
}

fn state_wrt(kernels: &[SpkFile], target: i32, center: i32, et: f64) -> Option<[f64; 6]> {
    for spk in kernels {
        if let Ok(s) = spk.state(target, center, et) {
            return Some(s);
        }
    }
    None
}

fn add_state(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] + b[0],
        a[1] + b[1],
        a[2] + b[2],
        a[3] + b[3],
        a[4] + b[4],
        a[5] + b[5],
    ]
}

pub fn rotation_matrix_from_angles(ra_deg: f64, dec_deg: f64, pm_deg: f64) -> [f64; 9] {
    let a = (90.0 + ra_deg).to_radians();
    let d = (90.0 - dec_deg).to_radians();
    let w = pm_deg.to_radians();
    let (sa, ca) = a.sin_cos();
    let (sd, cd) = d.sin_cos();
    let (sw, cw) = w.sin_cos();
    let rz_a = [ca, -sa, 0.0, sa, ca, 0.0, 0.0, 0.0, 1.0];
    let rx_d = [1.0, 0.0, 0.0, 0.0, cd, -sd, 0.0, sd, cd];
    let rz_w = [cw, -sw, 0.0, sw, cw, 0.0, 0.0, 0.0, 1.0];
    matmul(&rz_a, &matmul(&rx_d, &rz_w))
}

pub fn libration_matrix(phi_rad: f64, theta_rad: f64, psi_rad: f64) -> [f64; 9] {
    let (sp, cp) = phi_rad.sin_cos();
    let (st, ct) = theta_rad.sin_cos();
    let (ss, cs) = psi_rad.sin_cos();
    let r3p = [cp, sp, 0.0, -sp, cp, 0.0, 0.0, 0.0, 1.0];
    let r1t = [1.0, 0.0, 0.0, 0.0, ct, st, 0.0, -st, ct];
    let r3s = [cs, ss, 0.0, -ss, cs, 0.0, 0.0, 0.0, 1.0];
    matmul(&r3s, &matmul(&r1t, &r3p))
}

pub fn iau_angles_from_matrix(m: [f64; 9]) -> (f64, f64, f64) {
    let p = [m[6], m[7], m[8]];
    let ra = p[1].atan2(p[0]).to_degrees();
    let dec = p[2].asin().to_degrees();
    let n_norm = (p[0] * p[0] + p[1] * p[1]).sqrt();
    let n = [-p[1] / n_norm, p[0] / n_norm, 0.0];
    let t = [m[0], m[1], m[2]];
    let t_dot_p = t[0] * p[0] + t[1] * p[1] + t[2] * p[2];
    let tp = [
        t[0] - t_dot_p * p[0],
        t[1] - t_dot_p * p[1],
        t[2] - t_dot_p * p[2],
    ];
    let n_cross_tp = [
        n[1] * tp[2] - n[2] * tp[1],
        n[2] * tp[0] - n[0] * tp[2],
        n[0] * tp[1] - n[1] * tp[0],
    ];
    let w_num = n_cross_tp[0] * p[0] + n_cross_tp[1] * p[1] + n_cross_tp[2] * p[2];
    let w_den = n[0] * tp[0] + n[1] * tp[1] + n[2] * tp[2];
    (ra, dec, w_num.atan2(w_den).to_degrees())
}

pub fn full_orientation(
    wgccre: &PckBody,
    bpc_files: &[BpcFile],
    fk: &FkFile,
    body_id: i32,
    jd: f64,
) -> Option<(f64, f64, f64)> {
    let et = (jd - J2000_EPOCH) * 86400.0;
    for pa_frame in fk
        .frames
        .iter()
        .filter(|f| f.class == Some(2) && f.center == Some(body_id))
    {
        for bpc in bpc_files {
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
            let (ra2, dec2, w2) = iau_angles_from_matrix(m_me);
            if let Some((_, lin_dec, _)) = linear_orientation(wgccre, jd)
                && (dec2 - lin_dec).abs() > 90.0
            {
                eprintln!(
                    "orientation: body {} frame {} lands {:.1} deg from the iau pole — the chain is rejected, the iau series stands",
                    body_id,
                    pa_frame.name,
                    dec2 - lin_dec
                );
                continue;
            }
            return Some((ra2, dec2, w2));
        }
    }
    let tc = (jd - J2000_EPOCH) / 36525.0;
    Some((
        wgccre.pole_ra_at(tc)?,
        wgccre.pole_dec_at(tc)?,
        wgccre.pm_at(jd - J2000_EPOCH)?,
    ))
}

pub fn linear_orientation(wgccre: &PckBody, jd: f64) -> Option<(f64, f64, f64)> {
    let tc = (jd - J2000_EPOCH) / 36525.0;
    Some((
        wgccre.pole_ra_deg? + wgccre.pole_ra_rate_deg_per_century? * tc,
        wgccre.pole_dec_deg? + wgccre.pole_dec_rate_deg_per_century? * tc,
        wgccre.pm_deg? + wgccre.pm_rate_deg_per_day? * (jd - J2000_EPOCH),
    ))
}

fn wrap180(deg: f64) -> f64 {
    let mut x = deg % 360.0;
    if x > 180.0 {
        x -= 360.0;
    }
    if x < -180.0 {
        x += 360.0;
    }
    x
}

pub fn nutation_delta_fit(
    wgccre: &PckBody,
    bpc_files: &[BpcFile],
    fk: &FkFile,
    body_id: i32,
    mid_jd: f64,
    half_jd: f64,
) -> Option<(Vec<f64>, Vec<f64>, Vec<f64>)> {
    let nodes = chebyshev_nodes(N_SAMPLES);
    let mut samples: Vec<(f64, f64, f64)> = Vec::with_capacity(N_SAMPLES);
    for tau in &nodes {
        let jd = mid_jd + tau * half_jd;
        let full = full_orientation(wgccre, bpc_files, fk, body_id, jd)?;
        let lin = linear_orientation(wgccre, jd)?;
        samples.push((
            wrap180(full.0 - lin.0),
            full.1 - lin.1,
            wrap180(full.2 - lin.2),
        ));
    }
    let (ra_d, dec_d, pm_d) = (samples[0].0.abs(), samples[0].1.abs(), samples[0].2.abs());
    if ra_d < 1e-9 && dec_d < 1e-9 && pm_d < 1e-9 {
        return None;
    }
    chebyshev_fit(&samples, NUT_DEGREE)
}

pub type GranuleVec = Vec<f64>;
pub type Granule = (f64, f64, GranuleVec, GranuleVec, GranuleVec);
pub type RotationRec = (f64, [f64; 9]);

fn granule_probe_error(
    all_kernels: &[SpkFile],
    target: i32,
    days: f64,
    min_et: f64,
    max_et: f64,
) -> Option<f64> {
    let half_sec = days * 86400.0 / 2.0;
    let span = max_et - min_et;
    if !(half_sec > 0.0) || span < 2.0 * half_sec {
        return None;
    }
    let fit_nodes = chebyshev_nodes(N_SAMPLES);
    let probe_nodes = chebyshev_nodes(2 * N_SAMPLES);
    let n_probes = 16usize;
    let mut worst: Option<f64> = None;
    for k in 0..n_probes {
        let mid_et = min_et + (k as f64 + 0.5) * span / n_probes as f64;
        if mid_et - half_sec < min_et || mid_et + half_sec > max_et {
            continue;
        }
        let mut samples = Vec::with_capacity(N_SAMPLES);
        let mut valid = true;
        for tau in &fit_nodes {
            match state_ssb_multi(all_kernels, target, mid_et + tau * half_sec) {
                Some([x, y, z, _, _, _]) => samples.push((x * 1000.0, y * 1000.0, z * 1000.0)),
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            continue;
        }
        let Some((cx, cy, cz)) = chebyshev_fit(&samples, CHEBYSHEV_DEGREE) else {
            continue;
        };
        let mut err = 0.0_f64;
        for tau in &probe_nodes {
            let Some([x, y, z, _, _, _]) =
                state_ssb_multi(all_kernels, target, mid_et + tau * half_sec)
            else {
                valid = false;
                break;
            };
            let dx = chebyshev_eval_slice(&cx, *tau) - x * 1000.0;
            let dy = chebyshev_eval_slice(&cy, *tau) - y * 1000.0;
            let dz = chebyshev_eval_slice(&cz, *tau) - z * 1000.0;
            err = err.max((dx * dx + dy * dy + dz * dz).sqrt());
        }
        if !valid {
            continue;
        }
        worst = Some(worst.map_or(err, |w| w.max(err)));
    }
    worst
}

fn fitted_granule_days(
    all_kernels: &[SpkFile],
    target: i32,
    requested_days: f64,
    min_et: f64,
    max_et: f64,
) -> f64 {
    if !(requested_days > 0.0) {
        return requested_days;
    }
    let mut days = requested_days;
    while days > 0.25 {
        match granule_probe_error(all_kernels, target, days, min_et, max_et) {
            Some(err) if err <= GRANULE_FIT_TOLERANCE_M => return days,
            Some(_) => days /= 2.0,
            None => return requested_days,
        }
    }
    days
}

pub fn extract_granules(
    spk: &SpkFile,
    all_kernels: &[SpkFile],
    target: i32,
    wgccre: &PckBody,
    bpc_files: &[BpcFile],
    fk: &FkFile,
    granule_days: f64,
) -> (Vec<Granule>, Vec<RotationRec>, Vec<Granule>) {
    let mut granules = Vec::new();
    let mut rotations = Vec::new();
    let mut nutation = Vec::new();
    let segments = spk.segments();
    let relevant: Vec<_> = segments
        .iter()
        .filter(|s| s.target == target && matches!(s.data_type, 1 | 2 | 3 | 9 | 13 | 20))
        .collect();
    if relevant.is_empty() {
        return (granules, rotations, nutation);
    }
    let pck_id = pck_id_of(target);
    let mut min_et = f64::MAX;
    let mut max_et = f64::MIN;
    for seg in &relevant {
        if seg.start_et < min_et {
            min_et = seg.start_et;
        }
        if seg.end_et > max_et {
            max_et = seg.end_et;
        }
    }
    let granule_days = fitted_granule_days(all_kernels, target, granule_days, min_et, max_et);
    let granule_half_sec = granule_days * 86400.0 / 2.0;
    let n_granules = ((max_et - min_et) / (granule_days * 86400.0)).ceil() as usize;
    for i in 0..n_granules {
        let mid_et = min_et + (i as f64 + 0.5) * granule_days * 86400.0;
        let mid_jd = mid_et / 86400.0 + J2000_EPOCH;
        let half_jd = granule_days / 2.0;
        let cheb_nodes = chebyshev_nodes(N_SAMPLES);
        let mut samples_x = Vec::with_capacity(N_SAMPLES);
        let mut samples_y = Vec::with_capacity(N_SAMPLES);
        let mut samples_z = Vec::with_capacity(N_SAMPLES);
        let mut valid = true;
        for tau in &cheb_nodes {
            let et = mid_et + tau * granule_half_sec;
            match state_ssb_multi(all_kernels, target, et) {
                Some([x, y, z, _, _, _]) => {
                    samples_x.push(x * 1000.0);
                    samples_y.push(y * 1000.0);
                    samples_z.push(z * 1000.0);
                }
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            continue;
        }
        let combined: Vec<(f64, f64, f64)> = (0..N_SAMPLES)
            .map(|k| (samples_x[k], samples_y[k], samples_z[k]))
            .collect();
        if let Some((cx, cy, cz)) = chebyshev_fit(&combined, CHEBYSHEV_DEGREE) {
            granules.push((mid_jd, half_jd, cx, cy, cz));
        }
        if let Some((ra, dec, pm)) = full_orientation(wgccre, bpc_files, fk, pck_id, mid_jd) {
            rotations.push((mid_jd, rotation_matrix_from_angles(ra, dec, pm)));
        }
        if let Some((nra, ndec, npm)) =
            nutation_delta_fit(wgccre, bpc_files, fk, pck_id, mid_jd, half_jd)
        {
            nutation.push((mid_jd, half_jd, nra, ndec, npm));
        }
    }
    (granules, rotations, nutation)
}

pub fn write_binary(
    path: &str,
    body_name: &str,
    granules: &[Granule],
    rotations: &[RotationRec],
    nutation: &[Granule],
    wgccre: &PckBody,
    omega_g: Option<(f64, f64)>,
) -> bool {
    let medium_wire = crate::media::medium_wire_of(body_name);
    let mut n_sections: u32 = if medium_wire.is_some() { 3 } else { 2 };
    if !rotations.is_empty() {
        n_sections += 1;
    }
    if !nutation.is_empty() {
        n_sections += 1;
    }
    if omega_g.is_some() {
        n_sections += 1;
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(&MAGIC_HEADER);
    buf.extend_from_slice(&n_sections.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(granules.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(CHEBYSHEV_DEGREE as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    for (t0, dt, cx, cy, cz) in granules {
        buf.extend_from_slice(&t0.to_le_bytes());
        buf.extend_from_slice(&dt.to_le_bytes());
        for &c in cx {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        for &c in cy {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        for &c in cz {
            buf.extend_from_slice(&c.to_le_bytes());
        }
    }
    {
        let section_stype: u32 = 1;
        buf.extend_from_slice(&section_stype.to_le_bytes());
        buf.extend_from_slice(&12u32.to_le_bytes());
        buf.extend_from_slice(&17u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        let slots: [Option<f64>; 12] = [
            wgccre.pole_ra_deg,
            wgccre.pole_ra_rate_deg_per_century,
            wgccre.pole_dec_deg,
            wgccre.pole_dec_rate_deg_per_century,
            wgccre.pm_deg,
            wgccre.pm_rate_deg_per_day,
            wgccre.radii_m.map(|r| r[0]),
            wgccre.radii_m.map(|r| r[1]),
            wgccre.radii_m.map(|r| r[2]),
            wgccre.j2,
            wgccre.j4,
            wgccre.gm_m3_s2,
        ];
        let mut mask: u16 = 0;
        for (i, v) in slots.iter().enumerate() {
            match v {
                Some(x) => {
                    buf.extend_from_slice(&x.to_le_bytes());
                    mask |= 1 << i;
                }
                None => buf.extend_from_slice(&0.0_f64.to_le_bytes()),
            }
        }
        buf.extend_from_slice(&mask.to_le_bytes());
        buf.extend_from_slice(&[0u8; 6]);
    }
    if let Some(kernel_params) = medium_wire {
        let section_stype: u32 = 2;
        buf.extend_from_slice(&section_stype.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&17u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        for &p in &kernel_params {
            buf.extend_from_slice(&p.to_le_bytes());
        }
    }
    if !rotations.is_empty() {
        let section_stype: u32 = 3;
        buf.extend_from_slice(&section_stype.to_le_bytes());
        buf.extend_from_slice(&(rotations.len() as u32).to_le_bytes());
        buf.extend_from_slice(&8u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        for (t0, mat) in rotations {
            buf.extend_from_slice(&t0.to_le_bytes());
            for &v in mat {
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    if !nutation.is_empty() {
        let section_stype: u32 = 4;
        buf.extend_from_slice(&section_stype.to_le_bytes());
        buf.extend_from_slice(&(nutation.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(NUT_DEGREE as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        for (t0, dt, cx, cy, cz) in nutation {
            buf.extend_from_slice(&t0.to_le_bytes());
            buf.extend_from_slice(&dt.to_le_bytes());
            for &c in cx {
                buf.extend_from_slice(&c.to_le_bytes());
            }
            for &c in cy {
                buf.extend_from_slice(&c.to_le_bytes());
            }
            for &c in cz {
                buf.extend_from_slice(&c.to_le_bytes());
            }
        }
    }
    if let Some((omega_g_hz, sigma_hz)) = omega_g {
        let section_stype: u32 = 7;
        buf.extend_from_slice(&section_stype.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&omega_g_hz.to_le_bytes());
        buf.extend_from_slice(&sigma_hz.to_le_bytes());
        buf.extend_from_slice(&0.0_f64.to_le_bytes());
        buf.extend_from_slice(&0.0_f64.to_le_bytes());
        buf.extend_from_slice(&0.0_f64.to_le_bytes());
    }
    match std::fs::write(path, &buf) {
        Ok(()) => {
            eprintln!(
                "  {}: {} granules, {} rotations, {} nutation, {} B, omega_g {:?}",
                body_name,
                granules.len(),
                rotations.len(),
                nutation.len(),
                buf.len(),
                omega_g.map(|(v, _)| v)
            );
            true
        }
        Err(e) => {
            eprintln!("write {}: {}", path, e);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archivar::bsp_reader::daf::{DOUBLE_BYTES, DafFile, RECORD_BYTES};
    use crate::archivar::bsp_reader::spk::SpkFile;
    use crate::archivar::motion::{CHEBYSHEV_N, chebyshev_evaluate};

    const DATA_START_ADDR: u32 = 3 * (RECORD_BYTES as u32) / (DOUBLE_BYTES as u32) + 1;
    const SUMMARY_SIZE: usize = 2 * DOUBLE_BYTES + 6 * 4;

    struct SegSpec {
        target: i32,
        center: i32,
        state: [f64; 6],
    }

    fn synthetic_spk(segs: &[SegSpec]) -> SpkFile {
        let mut addrs = Vec::with_capacity(segs.len());
        let mut cursor = DATA_START_ADDR;
        for _ in segs {
            let start = cursor;
            let end = start + 8;
            addrs.push((start, end));
            cursor = end + 1;
        }
        let end_addr = cursor - 1;
        let mut buf = vec![0u8; end_addr as usize * DOUBLE_BYTES];

        buf[0..8].copy_from_slice(b"DAF/SPK ");
        let nd: u32 = 2;
        let ni: u32 = 6;
        buf[8..12].copy_from_slice(&nd.to_le_bytes());
        buf[12..16].copy_from_slice(&ni.to_le_bytes());
        let fward: u32 = 2;
        buf[76..80].copy_from_slice(&fward.to_le_bytes());
        buf[88..96].copy_from_slice(b"LTL-IEEE");

        let sum_rec = RECORD_BYTES;
        let nsum: f64 = segs.len() as f64;
        buf[sum_rec + 16..sum_rec + 24].copy_from_slice(&nsum.to_le_bytes());
        for (i, seg) in segs.iter().enumerate() {
            let soff = sum_rec + 24 + i * SUMMARY_SIZE;
            buf[soff..soff + 8].copy_from_slice(&0.0_f64.to_le_bytes());
            buf[soff + 8..soff + 16].copy_from_slice(&1.0e12_f64.to_le_bytes());
            let (sa, ea) = addrs[i];
            let ints: [i32; 6] = [seg.target, seg.center, 1, 9, sa as i32, ea as i32];
            for (k, v) in ints.iter().enumerate() {
                let off = soff + 16 + k * 4;
                buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
        }

        let name_rec = 2 * RECORD_BYTES;
        for (i, _) in segs.iter().enumerate() {
            let noff = name_rec + i * SUMMARY_SIZE;
            let name = format!("S{i}");
            buf[noff..noff + name.len()].copy_from_slice(name.as_bytes());
        }

        for (i, seg) in segs.iter().enumerate() {
            let (sa, _) = addrs[i];
            let base = (sa as usize - 1) * DOUBLE_BYTES;
            for k in 0..6 {
                let off = base + k * DOUBLE_BYTES;
                buf[off..off + DOUBLE_BYTES].copy_from_slice(&seg.state[k].to_le_bytes());
            }
            let eoff = base + 6 * DOUBLE_BYTES;
            buf[eoff..eoff + DOUBLE_BYTES].copy_from_slice(&0.0_f64.to_le_bytes());
            let toff = base + 7 * DOUBLE_BYTES;
            buf[toff..toff + DOUBLE_BYTES].copy_from_slice(&0.0_f64.to_le_bytes());
            buf[toff + DOUBLE_BYTES..toff + 2 * DOUBLE_BYTES]
                .copy_from_slice(&1.0_f64.to_le_bytes());
        }

        let daf = DafFile::from_data(buf).expect("synthetic DAF parses");
        SpkFile::from_daf(daf).expect("synthetic SPK parses")
    }

    #[test]
    fn chain_moon_planet_ssb() {
        let spk = synthetic_spk(&[
            SegSpec {
                target: 301,
                center: 399,
                state: [1.0, 2.0, 3.0, 0.0, 0.0, 0.0],
            },
            SegSpec {
                target: 399,
                center: 0,
                state: [10.0, 20.0, 30.0, 0.0, 0.0, 0.0],
            },
        ]);
        let kernels = [spk];
        let s = state_ssb_multi(&kernels, 301, 100.0).expect("resolves");
        assert_eq!(s, [11.0, 22.0, 33.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn juice_cross_kernel_chain() {
        let a = synthetic_spk(&[
            SegSpec {
                target: -28,
                center: 599,
                state: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            },
            SegSpec {
                target: -28,
                center: 10,
                state: [7.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            },
        ]);
        let b = synthetic_spk(&[
            SegSpec {
                target: 599,
                center: 0,
                state: [10.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            },
            SegSpec {
                target: 10,
                center: 0,
                state: [70.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            },
        ]);
        let kernels = [a, b];
        let s = state_ssb_multi(&kernels, -28, 100.0).expect("resolves");
        assert_eq!(s, [11.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn flyby_overlap_backtracking() {
        let a = synthetic_spk(&[
            SegSpec {
                target: -28,
                center: 7,
                state: [9.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            },
            SegSpec {
                target: -28,
                center: 599,
                state: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            },
        ]);
        let b = synthetic_spk(&[SegSpec {
            target: 599,
            center: 0,
            state: [10.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        }]);
        let kernels = [a, b];
        let s = state_ssb_multi(&kernels, -28, 100.0).expect("resolves");
        assert_eq!(s, [11.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn granule_fits_meet_at_the_shared_boundary() {
        fn curve(et: f64) -> (f64, f64, f64) {
            let base = 1.5e11;
            (
                base + 3.0e4 * et + 0.5 * 6.0e-3 * et * et,
                1.0e10 + 2.9e4 * et - 0.5 * 5.0e-3 * et * et,
                -4.0e9 + 1.0e4 * et + 0.5 * 2.0e-3 * et * et,
            )
        }
        let half = GRANULE_DAYS * 86400.0 / 2.0;
        let fit = |mid: f64| -> ([f64; CHEBYSHEV_N], [f64; CHEBYSHEV_N], [f64; CHEBYSHEV_N]) {
            let samples: Vec<(f64, f64, f64)> = chebyshev_nodes(N_SAMPLES)
                .iter()
                .map(|tau| curve(mid + tau * half))
                .collect();
            let (cx, cy, cz) = chebyshev_fit(&samples, CHEBYSHEV_DEGREE).expect("fits");
            let arr = |v: &Vec<f64>| {
                let mut a = [0.0f64; CHEBYSHEV_N];
                for (i, x) in v.iter().enumerate().take(CHEBYSHEV_N) {
                    a[i] = *x;
                }
                a
            };
            (arr(&cx), arr(&cy), arr(&cz))
        };
        let (ax, ay, az) = fit(0.0);
        let (bx, by, bz) = fit(GRANULE_DAYS * 86400.0);
        let (ex, ey, ez) = curve(half);
        let expected = [ex, ey, ez];
        let pa = [
            chebyshev_evaluate(&ax, 1.0),
            chebyshev_evaluate(&ay, 1.0),
            chebyshev_evaluate(&az, 1.0),
        ];
        let pb = [
            chebyshev_evaluate(&bx, -1.0),
            chebyshev_evaluate(&by, -1.0),
            chebyshev_evaluate(&bz, -1.0),
        ];
        for k in 0..3 {
            assert!(
                (pa[k] - expected[k]).abs() < 0.01,
                "granule fit misses the boundary by {} m",
                (pa[k] - expected[k]).abs()
            );
            assert!(
                (pa[k] - pb[k]).abs() < 0.01,
                "adjacent granules disagree at the boundary by {} m",
                (pa[k] - pb[k]).abs()
            );
        }
    }

    #[test]
    fn every_woven_body_declares_its_orientation_model() {
        let declaration = include_str!("kernels/body_models.tsv");
        let woven = crate::weberin::woven_major_bodies();
        assert!(!woven.is_empty(), "the weave declares no body");
        let mut seen: Vec<String> = Vec::new();
        for line in declaration.lines().skip(1).filter(|l| !l.trim().is_empty()) {
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(
                cols.len(),
                8,
                "body_models row is not eight columns: {line}"
            );
            let (body, naif, pck, model, kernel, frame_kernel, coverage, fallback) = (
                cols[0], cols[1], cols[2], cols[3], cols[4], cols[5], cols[6], cols[7],
            );
            assert!(
                matches!(model, "iau-tpc" | "de440-pa" | "de421-pa" | "iers-c04"),
                "{body} names an unknown orientation model: {model}"
            );
            let naif: i32 = naif.parse().unwrap_or_else(|_| panic!("{body}: naif id"));
            assert_eq!(
                pck_id_of(naif),
                pck.parse::<i32>()
                    .unwrap_or_else(|_| panic!("{body}: pck id")),
                "{body}: the pck id does not follow from the naif id"
            );
            let listed = body_table()
                .get(&naif)
                .map(|b| b.name.clone())
                .unwrap_or_default();
            assert_eq!(listed, body, "{body}: the naif id names a different body");
            match model {
                "de440-pa" | "de421-pa" => {
                    assert!(kernel.ends_with(".bpc"), "{body}: a binary pck is required");
                    assert!(
                        frame_kernel.ends_with(".tf"),
                        "{body}: the pck needs its frame kernel"
                    );
                    assert!(
                        coverage.contains(".."),
                        "{body}: the bpc interval must be named"
                    );
                    assert!(fallback != "absent", "{body}: a fallback must be named");
                }
                "iau-tpc" => assert!(kernel.ends_with(".tpc"), "{body}: an iau tpc is required"),
                _ => assert!(
                    kernel.ends_with(".tsv"),
                    "{body}: the eop kernel is the table"
                ),
            }
            let model_key = format!("{body}:{model}:{kernel}");
            assert!(
                !seen.contains(&model_key),
                "{body} {model} is declared twice"
            );
            seen.push(model_key);
            if !seen.contains(&body.to_string()) {
                seen.push(body.to_string());
            }
        }
        for body in &woven {
            assert!(
                seen.contains(body),
                "{body} is woven but declares no orientation model"
            );
        }
    }

    #[test]
    fn the_orientation_delta_wraps_at_360() {
        assert!((wrap180(370.0) - 10.0).abs() < 1e-12);
        assert!((wrap180(-370.0) + 10.0).abs() < 1e-12);
        assert!((wrap180(179.0) - 179.0).abs() < 1e-12);
        assert!((wrap180(-179.0) + 179.0).abs() < 1e-12);
        assert!((wrap180(-48265.0) - (-48265.0 + 134.0 * 360.0)).abs() < 1e-9);
    }

    #[test]
    fn libration_matrix_reads_the_pck_angles_in_radians() {
        let phi = (-3.102403_f64).to_radians();
        let theta = 24.342427_f64.to_radians();
        let psi = 146_921.186_402_f64.to_radians();
        let (ra, dec, w) = iau_angles_from_matrix(libration_matrix(phi, theta, psi));
        assert!(
            (ra - (-93.1024)).abs() < 2e-3,
            "phi - 90 deg is the pole right ascension, was {ra}"
        );
        assert!(
            (dec - 65.6576).abs() < 2e-3,
            "90 - theta is the pole declination, was {dec}"
        );
        assert!(
            (w - 41.1864).abs() < 2e-3,
            "psi is the prime meridian, was {w}"
        );
    }

    #[test]
    fn iau_angles_from_matrix_reproduces_the_erfa_wgccre_reference() {
        let m = [
            0.494_204_473_151_142_74,
            -0.630_780_258_477_805_3,
            -0.598_229_223_819_828_5,
            0.746_145_815_710_766_4,
            0.660_902_448_718_184,
            -0.080_463_500_890_920_72,
            0.446_125_946_807_307_27,
            -0.406_600_810_123_370_6,
            0.797_274_996_969_240_4,
        ];
        let (ra, dec, w) = iau_angles_from_matrix(m);
        assert!((ra - (-42.346_156)).abs() < 1e-6, "ra {ra}");
        assert!((dec - 52.870_666).abs() < 1e-6, "dec {dec}");
        assert!((w - (-97.660_468)).abs() < 1e-5, "w {w}");
    }
}
