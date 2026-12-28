use omegaflow::cdn::keep_local;
use omegaflow::cif::{Crystal, parse_cif};
use omegaflow::eels::{EelsBin, EelsProfile, encode_eels_bin};
use omegaflow::matfile::{MatData, parse_mat};
use omegaflow::rixs::{
    ChargeBin, ChargeSpectrumBin, MEV_TO_HZ, SpinBin, SpinOscillator, SpinSpectrumBin,
    charge_oscillators, encode_rixc_tsv, format_spin_text, parse_rixc_tsv, parse_rixs_mev,
    parse_sw_spin, spin_oscillators,
};
use std::process::Command;

const MAGIC: [u8; 2] = [0xCF, 0x86];
const VERSION: u8 = 0x01;
const ANGSTROM_M: f64 = 1.0e-10;

fn fetch(url: &str) -> Option<String> {
    let out = Command::new("curl")
        .arg("-sSf")
        .arg("-m")
        .arg("180")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() {
        String::from_utf8(out.stdout).ok()
    } else {
        eprintln!(
            "curl {} http {}: {}",
            url,
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        None
    }
}

fn cod_url(id: &str) -> String {
    format!("https://www.crystallography.net/cod/{}.cif", id)
}

fn encode_crystal(crystal: &Crystal, lab: Option<(f64, f64, f64)>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
    for v in [
        crystal.a * ANGSTROM_M,
        crystal.b * ANGSTROM_M,
        crystal.c * ANGSTROM_M,
        crystal.alpha_deg,
        crystal.beta_deg,
        crystal.gamma_deg,
    ] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(crystal.space_group).to_le_bytes());
    out.extend_from_slice(&(crystal.atoms.len() as u32).to_le_bytes());
    push_lab(&mut out, lab);
    for atom in &crystal.atoms {
        out.extend_from_slice(&atom.species);
        out.push(atom.wyckoff);
        out.extend_from_slice(&[0u8; 3]);
        for f in atom.fract {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&atom.occupancy.to_le_bytes());
    }
    out
}

fn push_lab(out: &mut Vec<u8>, lab: Option<(f64, f64, f64)>) {
    match lab {
        Some((lat, lon, alt)) => {
            out.extend_from_slice(&lat.to_le_bytes());
            out.extend_from_slice(&lon.to_le_bytes());
            out.extend_from_slice(&alt.to_le_bytes());
            out.push(1u8);
        }
        None => {
            out.extend_from_slice(&0.0f64.to_le_bytes());
            out.extend_from_slice(&0.0f64.to_le_bytes());
            out.extend_from_slice(&0.0f64.to_le_bytes());
            out.push(0u8);
        }
    }
}

fn parse_doping(prefix: &str) -> Option<u8> {
    match prefix {
        "UD" => Some(0),
        "OD1" => Some(1),
        "OD2" => Some(2),
        _ => None,
    }
}

fn parse_rlu(token: &str) -> Option<f64> {
    let fixed = token.replace('p', ".");
    fixed.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_folder(name: &str) -> Option<(u8, f64, f64)> {
    let parts: Vec<&str> = name.split('_').collect();
    if parts.len() != 3 {
        return None;
    }
    let doping = parse_doping(parts[0])?;
    let q_h = parse_rlu(parts[1])?;
    let q_l = parse_rlu(parts[2])?;
    Some((doping, q_h, q_l))
}

fn harvest_rixs(dir: &str) -> Vec<SpinSpectrumBin> {
    let mut out = Vec::new();
    let mut stack = vec![std::path::PathBuf::from(dir)];
    while let Some(path) = stack.pop() {
        if path.file_name().map_or(false, |n| {
            let n = n.to_string_lossy();
            n.starts_with("__MACOSX") || n == "Theory_figures" || n == "codes"
        }) {
            continue;
        }
        if path.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&path) {
                for e in rd.flatten() {
                    stack.push(e.path());
                }
            }
            continue;
        }
        if path.file_name().map_or(false, |n| n == "sw_spin.txt") {
            let folder = path
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string());
            if let Some((doping, q_h, q_l)) = folder.as_deref().and_then(parse_folder) {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    if let Some(spec) = parse_sw_spin(&text) {
                        out.push(SpinSpectrumBin {
                            doping,
                            q_h,
                            q_l,
                            oscillators: spin_oscillators(&spec),
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| {
        (a.doping, a.q_h.to_bits(), a.q_l.to_bits()).cmp(&(
            b.doping,
            b.q_h.to_bits(),
            b.q_l.to_bits(),
        ))
    });
    out
}

fn harvest_plasmon(dir: &str) -> Vec<(f64, u8, Vec<omegaflow::rixs::SpinOscillator>)> {
    let mut out = Vec::new();
    let mut stack = vec![std::path::PathBuf::from(dir)];
    while let Some(path) = stack.pop() {
        if path.file_name().map_or(false, |n| {
            let n = n.to_string_lossy();
            n.starts_with("__MACOSX") || n == ".DS_Store"
        }) {
            continue;
        }
        if path.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&path) {
                for e in rd.flatten() {
                    stack.push(e.path());
                }
            }
            continue;
        }
        let is_txt = path.extension().map_or(false, |e| e == "txt");
        if !is_txt {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some(spec) = parse_rixs_mev(&text) {
                out.push((spec.momentum, spec.axis, charge_oscillators(&spec)));
            }
        }
    }
    out.sort_by(|a, b| (a.1, a.0.to_bits()).cmp(&(b.1, b.0.to_bits())));
    out
}

fn median_gap(v: &[f64]) -> Option<f64> {
    let mut gaps: Vec<f64> = v
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .filter(|&g| g > 0.0 && g.is_finite())
        .collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    gaps.get(gaps.len() / 2).copied()
}

fn harvest_eels(path: &str) -> Vec<(u32, Vec<SpinOscillator>)> {
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("crystal_compiler: --eels {} reads void", path);
        return Vec::new();
    };
    let Some(arrays) = parse_mat(&bytes) else {
        eprintln!("crystal_compiler: --eels {} parses void", path);
        return Vec::new();
    };
    let ene = arrays
        .iter()
        .find(|a| a.name == "ene")
        .and_then(|a| match &a.data {
            MatData::Double(v) => Some(v),
            _ => None,
        });
    let profile = arrays
        .iter()
        .find(|a| a.name == "eels_lineprofile")
        .and_then(|a| match &a.data {
            MatData::Double(v) => Some((a.dims.clone(), v)),
            _ => None,
        });
    let (Some(ene), Some((dims, profile))) = (ene, profile) else {
        eprintln!(
            "crystal_compiler: --eels {} carries no ene/eels_lineprofile",
            path
        );
        return Vec::new();
    };
    if dims.len() != 2 || ene.len() != dims[1] || profile.len() != dims[0] * dims[1] {
        eprintln!("crystal_compiler: --eels {} axis shape void", path);
        return Vec::new();
    }
    let n_rows = dims[0];
    let n_cols = dims[1];
    let Some(bin_width) = median_gap(ene).map(|g| g * MEV_TO_HZ) else {
        eprintln!(
            "crystal_compiler: --eels {} carries no positive energy gap — the bin width stays absent",
            path
        );
        return Vec::new();
    };
    let mut out = Vec::new();
    for i in 0..n_rows {
        let mut osc = Vec::new();
        for j in 0..n_cols {
            let e = ene[j];
            if e > 0.0 {
                osc.push(SpinOscillator {
                    freq_hz: e * MEV_TO_HZ,
                    bin_width_hz: bin_width,
                    val: profile[i + j * n_rows],
                    err: 0.0,
                });
            }
        }
        if !osc.is_empty() {
            out.push((i as u32, osc));
        }
    }
    out
}

fn mat_dump(path: &str) {
    let Some(bytes) = std::fs::read(path).ok() else {
        eprintln!("crystal_compiler: {} reads void", path);
        return;
    };
    let Some(arrays) = parse_mat(&bytes) else {
        eprintln!("crystal_compiler: {} parses void", path);
        return;
    };
    for a in &arrays {
        let (kind, len) = match &a.data {
            MatData::Double(v) => ("double", v.len()),
            MatData::Single(v) => ("single", v.len()),
            MatData::Int32(v) => ("int32", v.len()),
            MatData::Char(v) => ("char", v.len()),
            MatData::Struct(f) => ("struct", f.len()),
            MatData::Cell(c) => ("cell", c.len()),
            MatData::Empty => ("empty", 0),
        };
        eprintln!("mat: {} dims {:?} {} len {}", a.name, a.dims, kind, len);
        if let MatData::Double(v) = &a.data {
            if !v.is_empty() {
                eprintln!("  first: {:?}", &v[..v.len().min(6)]);
            }
        }
    }
}

fn materialize_zip(src: &str) -> Option<(String, Option<std::path::PathBuf>)> {
    if !(src.starts_with("http://") || src.starts_with("https://")) {
        return Some((src.to_string(), None));
    }
    let bytes = omegaflow::archivar::fetch_raw_bytes(src)?;
    let dir = std::path::PathBuf::from(omegaflow::temp_path("crystal_zip"));
    std::fs::create_dir_all(&dir).ok()?;
    let mut any = 0usize;
    omegaflow::inflate::zip_members(&bytes, |name, data| {
        let p = dir.join(name);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&p, data).is_ok() {
            any += 1;
        }
    });
    if any == 0 {
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    }
    Some((dir.to_string_lossy().into_owned(), Some(dir)))
}

fn materialize_file(src: &str) -> Option<(String, Option<std::path::PathBuf>)> {
    if !(src.starts_with("http://") || src.starts_with("https://")) {
        return Some((src.to_string(), None));
    }
    let bytes = omegaflow::archivar::fetch_raw_bytes(src)?;
    let path = std::path::PathBuf::from(omegaflow::temp_path("crystal_file"));
    std::fs::write(&path, bytes).ok()?;
    Some((path.to_string_lossy().into_owned(), Some(path)))
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cods: Vec<String> = Vec::new();
    let mut rixs_dirs: Vec<String> = Vec::new();
    let mut plasmon_dirs: Vec<String> = Vec::new();
    let mut mat_files: Vec<String> = Vec::new();
    let mut eels_files: Vec<String> = Vec::new();
    let mut lab: Option<(f64, f64, f64)> = None;
    let mut ci_mode = false;
    let mut out_dir = String::from(".");
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--cod" => {
                i += 1;
                if let Some(id) = args.get(i) {
                    cods.push(id.clone());
                }
            }
            "--rixs" => {
                i += 1;
                if let Some(d) = args.get(i) {
                    rixs_dirs.push(d.clone());
                }
            }
            "--plasmon" => {
                i += 1;
                if let Some(d) = args.get(i) {
                    plasmon_dirs.push(d.clone());
                }
            }
            "--mat" => {
                i += 1;
                if let Some(f) = args.get(i) {
                    mat_files.push(f.clone());
                }
            }
            "--eels" => {
                i += 1;
                if let Some(f) = args.get(i) {
                    eels_files.push(f.clone());
                }
            }
            "--lab" => {
                if args.len() >= i + 4 {
                    let lat = args[i + 1].parse::<f64>().ok();
                    let lon = args[i + 2].parse::<f64>().ok();
                    let alt = args[i + 3].parse::<f64>().ok();
                    if let (Some(lat), Some(lon), Some(alt)) = (lat, lon, alt) {
                        if lat.is_finite() && lon.is_finite() && alt.is_finite() {
                            lab = Some((lat, lon, alt));
                        }
                    }
                    i += 3;
                }
            }
            "--ci-mode" => ci_mode = true,
            "--out" => {
                i += 1;
                if let Some(d) = args.get(i) {
                    out_dir = d.clone();
                }
            }
            _ => {}
        }
        i += 1;
    }
    if cods.is_empty()
        && rixs_dirs.is_empty()
        && plasmon_dirs.is_empty()
        && mat_files.is_empty()
        && eels_files.is_empty()
    {
        eprintln!(
            "crystal_compiler: no --cod <id>, --rixs <dir>, --plasmon <dir>, --mat <file> or --eels <file> given"
        );
        std::process::exit(1);
    }
    let mut compiled = 0usize;
    for id in &cods {
        let url = cod_url(id);
        let Some(text) = fetch(&url) else {
            eprintln!("crystal_compiler: {} carries no CIF", id);
            continue;
        };
        let Some(crystal) = parse_cif(&text) else {
            eprintln!("crystal_compiler: {} parses void", id);
            continue;
        };
        let atom_count = crystal.atoms.len();
        let volume = crystal.cell_volume() * ANGSTROM_M.powi(3);
        let path = format!("{}/crystal_{}.bin", out_dir, id);
        let bytes = encode_crystal(&crystal, lab);
        if let Err(e) = std::fs::write(&path, &bytes) {
            eprintln!("crystal_compiler: write {} returned {}", path, e);
            continue;
        }
        eprintln!(
            "crystal_compiler: {} {} atoms, volume {:.3e} m^3, anchor {} -> {}",
            id,
            atom_count,
            volume,
            match lab {
                Some(_) => "lab",
                None => "pending",
            },
            path,
        );
        if ci_mode {
            let _ = keep_local("crystallography.net", &path);
        }
        compiled += 1;
    }
    for dir in &rixs_dirs {
        let Some((work, temp)) = materialize_zip(dir) else {
            eprintln!("crystal_compiler: --rixs {} fetch/zip stayed unread", dir);
            continue;
        };
        let spectra = harvest_rixs(&work);
        if let Some(t) = temp {
            let _ = std::fs::remove_dir_all(t);
        }
        if spectra.is_empty() {
            eprintln!("crystal_compiler: --rixs {} carries no sw_spin.txt", dir);
            continue;
        }
        let osc_total: usize = spectra.iter().map(|s| s.oscillators.len()).sum();
        let n_spectra = spectra.len();
        let path = format!("{}/rixs_spin.txt", out_dir);
        let text = format_spin_text(&SpinBin { lab, spectra });
        if let Err(e) = std::fs::write(&path, text.as_bytes()) {
            eprintln!("crystal_compiler: write {} returned {}", path, e);
            continue;
        }
        eprintln!(
            "crystal_compiler: rixs {} spectra, {} oscillators, anchor {} -> {}",
            n_spectra,
            osc_total,
            match lab {
                Some(_) => "lab",
                None => "pending",
            },
            path,
        );
        if ci_mode {
            let _ = keep_local("crystallography.net", &path);
        }
        compiled += 1;
    }
    for dir in &plasmon_dirs {
        let Some((work, temp)) = materialize_zip(dir) else {
            eprintln!(
                "crystal_compiler: --plasmon {} fetch/zip stayed unread",
                dir
            );
            continue;
        };
        let spectra = harvest_plasmon(&work);
        if let Some(t) = temp {
            let _ = std::fs::remove_dir_all(t);
        }
        if spectra.is_empty() {
            eprintln!(
                "crystal_compiler: --plasmon {} carries no RIXS meV spectra",
                dir
            );
            continue;
        }
        let osc_total: usize = spectra.iter().map(|(_, _, o)| o.len()).sum();
        let n_spectra = spectra.len();
        let path = format!("{}/rixs_charge.tsv", out_dir);
        let bin = ChargeBin {
            lab,
            spectra: spectra
                .iter()
                .map(|(momentum, axis, oscillators)| ChargeSpectrumBin {
                    momentum: *momentum,
                    axis: *axis,
                    oscillators: oscillators.clone(),
                })
                .collect(),
        };
        let Some(text) = encode_rixc_tsv(&bin) else {
            eprintln!(
                "crystal_compiler: charge spectra carry no finite value — TSV stays unwritten"
            );
            continue;
        };
        if parse_rixc_tsv(&text).is_none() {
            eprintln!("crystal_compiler: charge TSV roundtrip void — TSV stays unwritten");
            continue;
        }
        if let Err(e) = std::fs::write(&path, &text) {
            eprintln!("crystal_compiler: write {} returned {}", path, e);
            continue;
        }
        eprintln!(
            "crystal_compiler: plasmon {} spectra, {} oscillators, anchor {} -> {}",
            n_spectra,
            osc_total,
            match lab {
                Some(_) => "lab",
                None => "pending",
            },
            path,
        );
        if ci_mode {
            let _ = keep_local("crystallography.net", &path);
        }
        compiled += 1;
    }
    for f in &mat_files {
        let Some((work, temp)) = materialize_file(f) else {
            eprintln!("crystal_compiler: --mat {} stayed unread", f);
            continue;
        };
        mat_dump(&work);
        if let Some(t) = temp {
            let _ = std::fs::remove_file(t);
        }
    }
    for f in &eels_files {
        let Some((work, temp)) = materialize_file(f) else {
            eprintln!("crystal_compiler: --eels {} stayed unread", f);
            continue;
        };
        let spectra = harvest_eels(&work);
        if let Some(t) = temp {
            let _ = std::fs::remove_file(t);
        }
        if spectra.is_empty() {
            continue;
        }
        let osc_total: usize = spectra.iter().map(|(_, o)| o.len()).sum();
        let path = format!("{}/eels_acoustic.bin", out_dir);
        let bin = EelsBin {
            lab,
            profiles: spectra
                .iter()
                .map(|(profile_index, oscillators)| EelsProfile {
                    profile_index: *profile_index,
                    oscillators: oscillators.clone(),
                })
                .collect(),
        };
        let bytes = encode_eels_bin(&bin);
        if let Err(e) = std::fs::write(&path, &bytes) {
            eprintln!("crystal_compiler: write {} returned {}", path, e);
            continue;
        }
        eprintln!(
            "crystal_compiler: eels {} profiles, {} oscillators, anchor {} -> {}",
            spectra.len(),
            osc_total,
            match lab {
                Some(_) => "lab",
                None => "pending",
            },
            path,
        );
        if ci_mode {
            let _ = keep_local("crystallography.net", &path);
        }
        compiled += 1;
    }
    eprintln!("crystal_compiler: {} asset compiled", compiled);
}
