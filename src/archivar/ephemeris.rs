use std::collections::{HashMap, HashSet};

use crate::bpc::BpcFile;
use crate::bsp_reader::spk::SpkFile;
use crate::fk::FkFile;
use crate::mat::matmul;
use crate::pck::PckBody;

pub const J2000_EPOCH: f64 = 2451545.0;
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
    let pa_frames: Vec<_> = fk
        .frames
        .iter()
        .filter(|f| f.class == Some(2) && f.center == Some(body_id))
        .collect();
    if !bpc_files.is_empty() || !pa_frames.is_empty() {
        for pa_frame in &pa_frames {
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
                        "orientation: body {} frame {} lands {:.1} deg from the iau pole — the chain is rejected",
                        body_id,
                        pa_frame.name,
                        dec2 - lin_dec
                    );
                    continue;
                }
                return Some((ra2, dec2, w2));
            }
        }
        return None;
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

#[cfg(test)]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archivar::bsp_reader::daf::{DOUBLE_BYTES, DafFile, RECORD_BYTES};
    use crate::archivar::bsp_reader::spk::SpkFile;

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
