use omegaflow::archivar::hapi_csv::write_tsv;
use omegaflow::cdf::{CdfFile, CdfVar, is_epoch_type, value_present};
use omegaflow::cdf25::{Cdf25File, Cdf25Var};
use omegaflow::netcdf::{NetcdfFile, html_hrefs};
use std::collections::{HashMap, HashSet};
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    MmsLasp,
    ThemisSsl,
    S3Daily,
    S3Monthly,
    SaberGats,
}

struct ColSpec {
    opts: &'static [(&'static str, Option<usize>)],
}

struct Spec {
    kind: Kind,
    base: &'static str,
    cols: &'static [ColSpec],
    time_hints: &'static [&'static str],
    nchan: Option<u32>,
}

static EDP_COLS: [ColSpec; 3] = [
    ColSpec {
        opts: &[("mms1_edp_dce_gse_fast_l2", Some(0))],
    },
    ColSpec {
        opts: &[("mms1_edp_dce_gse_fast_l2", Some(1))],
    },
    ColSpec {
        opts: &[("mms1_edp_dce_gse_fast_l2", Some(2))],
    },
];
static FGM_COLS: [ColSpec; 3] = [
    ColSpec {
        opts: &[
            ("mms1_fgm_b_gse_srvy_l2_clean", Some(0)),
            ("mms1_fgm_b_gse_srvy_l2", Some(0)),
        ],
    },
    ColSpec {
        opts: &[
            ("mms1_fgm_b_gse_srvy_l2_clean", Some(1)),
            ("mms1_fgm_b_gse_srvy_l2", Some(1)),
        ],
    },
    ColSpec {
        opts: &[
            ("mms1_fgm_b_gse_srvy_l2_clean", Some(2)),
            ("mms1_fgm_b_gse_srvy_l2", Some(2)),
        ],
    },
];
static FPI_COLS: [ColSpec; 4] = [
    ColSpec {
        opts: &[("mms1_des_numberdensity_fast", None)],
    },
    ColSpec {
        opts: &[("mms1_des_bulkv_gse_fast", Some(0))],
    },
    ColSpec {
        opts: &[("mms1_des_bulkv_gse_fast", Some(1))],
    },
    ColSpec {
        opts: &[("mms1_des_bulkv_gse_fast", Some(2))],
    },
];
static PSP_MERGED_COLS: [ColSpec; 7] = [
    ColSpec {
        opts: &[("BR", None)],
    },
    ColSpec {
        opts: &[("BT", None)],
    },
    ColSpec {
        opts: &[("BN", None)],
    },
    ColSpec {
        opts: &[("B", None)],
    },
    ColSpec {
        opts: &[("ProtonSpeed", None)],
    },
    ColSpec {
        opts: &[("protonDensity", None)],
    },
    ColSpec {
        opts: &[("protonTemp", None)],
    },
];
static PSP_FIELDS_COLS: [ColSpec; 3] = [
    ColSpec {
        opts: &[
            ("psp_fld_l2_mag_RTN", Some(0)),
            ("psp_fld_l2_mag_RTN_1min", Some(0)),
        ],
    },
    ColSpec {
        opts: &[
            ("psp_fld_l2_mag_RTN", Some(1)),
            ("psp_fld_l2_mag_RTN_1min", Some(1)),
        ],
    },
    ColSpec {
        opts: &[
            ("psp_fld_l2_mag_RTN", Some(2)),
            ("psp_fld_l2_mag_RTN_1min", Some(2)),
        ],
    },
];
static PSP_SWEAP_COLS: [ColSpec; 2] = [
    ColSpec {
        opts: &[("np_moment_gd", None), ("np_moment", None)],
    },
    ColSpec {
        opts: &[("wp_moment_gd", None), ("wp_moment", None)],
    },
];
static SOLO_RPW_COLS: [ColSpec; 1] = [ColSpec {
    opts: &[("SN_RMS_E", None)],
}];
static THEMIS_FGM_COLS: [ColSpec; 4] = [
    ColSpec {
        opts: &[("tha_fgs_btotal", None)],
    },
    ColSpec {
        opts: &[("tha_fgs_gse", Some(0))],
    },
    ColSpec {
        opts: &[("tha_fgs_gse", Some(1))],
    },
    ColSpec {
        opts: &[("tha_fgs_gse", Some(2))],
    },
];
static THEMIS_MOM_COLS: [ColSpec; 4] = [
    ColSpec {
        opts: &[("tha_peim_density", None)],
    },
    ColSpec {
        opts: &[("tha_peim_velocity_gse", Some(0))],
    },
    ColSpec {
        opts: &[("tha_peim_velocity_gse", Some(1))],
    },
    ColSpec {
        opts: &[("tha_peim_velocity_gse", Some(2))],
    },
];
static THEMIS_ABK_COLS: [ColSpec; 3] = [
    ColSpec {
        opts: &[("thg_magh_abk", None), ("thg_mag_abk", Some(0))],
    },
    ColSpec {
        opts: &[("thg_magd_abk", None), ("thg_mag_abk", Some(1))],
    },
    ColSpec {
        opts: &[("thg_magz_abk", None), ("thg_mag_abk", Some(2))],
    },
];
static WIND_MFI_COLS: [ColSpec; 3] = [
    ColSpec {
        opts: &[("BGSE", Some(0))],
    },
    ColSpec {
        opts: &[("BGSE", Some(1))],
    },
    ColSpec {
        opts: &[("BGSE", Some(2))],
    },
];
static WIND_GSM_COLS: [ColSpec; 3] = [
    ColSpec {
        opts: &[("BGSM", Some(0))],
    },
    ColSpec {
        opts: &[("BGSM", Some(1))],
    },
    ColSpec {
        opts: &[("BGSM", Some(2))],
    },
];
static WIND_SWE_H0_COLS: [ColSpec; 3] = [
    ColSpec {
        opts: &[("Te", None)],
    },
    ColSpec {
        opts: &[("el_bulk_vel_magn", None)],
    },
    ColSpec {
        opts: &[("el_density", None)],
    },
];
static WIND_SWE_K0_COLS: [ColSpec; 4] = [
    ColSpec {
        opts: &[("V_GSE", Some(0))],
    },
    ColSpec {
        opts: &[("V_GSE", Some(1))],
    },
    ColSpec {
        opts: &[("V_GSE", Some(2))],
    },
    ColSpec {
        opts: &[("Np", None)],
    },
];

fn spec_for(key: &str) -> Option<Spec> {
    match key {
        "mms_edp" => Some(Spec {
            kind: Kind::MmsLasp,
            base: "https://lasp.colorado.edu/mms/sdc/public/data/mms1/edp/fast/l2/dce/",
            cols: &EDP_COLS,
            time_hints: &["mms1_edp_epoch_fast_l2", "Epoch"],
            nchan: None,
        }),
        "mms_fgm" => Some(Spec {
            kind: Kind::MmsLasp,
            base: "https://lasp.colorado.edu/mms/sdc/public/data/mms1/fgm/srvy/l2/",
            cols: &FGM_COLS,
            time_hints: &["Epoch", "mms1_fgm_srvy_Epoch"],
            nchan: None,
        }),
        "mms_fpi" => Some(Spec {
            kind: Kind::MmsLasp,
            base: "https://lasp.colorado.edu/mms/sdc/public/data/mms1/fpi/fast/l2/des-moms/",
            cols: &FPI_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "psp_merged" => Some(Spec {
            kind: Kind::S3Monthly,
            base: "spdf/cdaweb/data/psp/coho1hr_magplasma/cdf/",
            cols: &PSP_MERGED_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "psp_fields" => Some(Spec {
            kind: Kind::S3Daily,
            base: "spdf/cdaweb/data/psp/fields/l2/mag_rtn_1min/",
            cols: &PSP_FIELDS_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "psp_sweap" => Some(Spec {
            kind: Kind::S3Daily,
            base: "spdf/cdaweb/data/psp/sweap/spc/l3/l3i/",
            cols: &PSP_SWEAP_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "solo_rpw" => Some(Spec {
            kind: Kind::S3Daily,
            base: "spdf/cdaweb/data/solar-orbiter/rpw/science/l2/tds-surv-stat/",
            cols: &SOLO_RPW_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "themis_fgm" => Some(Spec {
            kind: Kind::ThemisSsl,
            base: "https://themis.ssl.berkeley.edu/data/themis/tha/l2/fgm/",
            cols: &THEMIS_FGM_COLS,
            time_hints: &["tha_fgs_epoch", "Epoch"],
            nchan: None,
        }),
        "themis_mom" => Some(Spec {
            kind: Kind::ThemisSsl,
            base: "https://themis.ssl.berkeley.edu/data/themis/tha/l2/mom/",
            cols: &THEMIS_MOM_COLS,
            time_hints: &["tha_peim_epoch", "Epoch"],
            nchan: None,
        }),
        "themis_abk" => Some(Spec {
            kind: Kind::ThemisSsl,
            base: "https://themis.ssl.berkeley.edu/data/themis/thg/l2/mag/abk/",
            cols: &THEMIS_ABK_COLS,
            time_hints: &["thg_mag_abk_epoch", "thg_mag_abk_time", "Epoch"],
            nchan: None,
        }),
        "saber" => Some(Spec {
            kind: Kind::SaberGats,
            base: "https://data.gats-inc.com/saber/Version2_0/Level2A/",
            cols: &[],
            time_hints: &[],
            nchan: Some(400),
        }),
        "wind_mfi_h0" => Some(Spec {
            kind: Kind::S3Daily,
            base: "spdf/cdaweb/data/wind/mfi/mfi_h0/",
            cols: &WIND_MFI_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "wind_swe_h0" => Some(Spec {
            kind: Kind::S3Daily,
            base: "spdf/cdaweb/data/wind/swe/swe_h0/",
            cols: &WIND_SWE_H0_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "wind_mfi_h2" => Some(Spec {
            kind: Kind::S3Daily,
            base: "spdf/cdaweb/data/wind/mfi/mfi_h0/",
            cols: &WIND_GSM_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        "wind_swe_k0" => Some(Spec {
            kind: Kind::S3Daily,
            base: "spdf/cdaweb/data/wind/swe/swe_k0/",
            cols: &WIND_SWE_K0_COLS,
            time_hints: &["Epoch"],
            nchan: None,
        }),
        _ => None,
    }
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn day_of_year(y: i64, m: i64, d: i64) -> Option<i64> {
    let a = omegaflow::lsk::days_from_civil(y, 1, 1)?;
    let b = omegaflow::lsk::days_from_civil(y, m, d)?;
    let n = b - a + 1;
    (1..=366).contains(&n).then_some(n)
}

fn date_list(tmin: f64, tmax: f64) -> Vec<(i64, i64, i64)> {
    let d0 = (tmin / 86400.0).floor() as i64;
    let d1 = (tmax / 86400.0).ceil() as i64;
    let mut out = Vec::new();
    let mut d = d0;
    while d <= d1 && out.len() < 400 {
        out.push(civil_from_days(d));
        d += 1;
    }
    out
}

fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .arg("-sS")
        .arg("-L")
        .arg("--fail")
        .arg("--connect-timeout")
        .arg("10")
        .arg("-m")
        .arg("180")
        .arg(url)
        .output()
        .ok()?;
    if out.status.success() && !out.stdout.is_empty() {
        Some(out.stdout)
    } else {
        eprintln!("archive: fetch void ({url})");
        None
    }
}

fn s3_keys(prefix: &str) -> Vec<String> {
    let url = format!(
        "https://gov-nasa-hdrl-data1.s3.amazonaws.com/?list-type=2&prefix={prefix}&max-keys=1000"
    );
    let Some(body) = super::fetch_text(&url) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut rest = body.as_str();
    while let Some(i) = rest.find("<Key>") {
        rest = &rest[i + 5..];
        let Some(j) = rest.find("</Key>") else {
            break;
        };
        out.push(rest[..j].to_string());
        rest = &rest[j + 6..];
    }
    out
}

fn join_url(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_string()
    } else if href.starts_with('/') {
        match base.find("://").and_then(|i| base[i + 3..].find('/')) {
            Some(i) => {
                let host_end = base.find("://").unwrap() + 3 + i;
                format!("{}{}", &base[..host_end], href)
            }
            None => format!("{base}{href}"),
        }
    } else {
        format!("{base}{}", href.trim_start_matches("./"))
    }
}

fn archive_urls(spec: &Spec, dates: &[(i64, i64, i64)]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    match spec.kind {
        Kind::MmsLasp => {
            let mut months: HashMap<(i64, i64), Vec<String>> = HashMap::new();
            for &(y, m, d) in dates {
                let dir = format!("{}{:04}/{:02}/", spec.base, y, m);
                let entries = months.entry((y, m)).or_insert_with(|| {
                    let mut found = Vec::new();
                    if let Some(body) = super::fetch_text(&dir) {
                        for href in html_hrefs(&body) {
                            if href.ends_with(".cdf") && !href.starts_with('?') {
                                found.push(join_url(&dir, &href));
                            }
                        }
                    }
                    found
                });
                let token = format!("{y:04}{m:02}{d:02}");
                for url in entries.iter() {
                    if url.contains(&token) && seen.insert(url.clone()) {
                        out.push(url.clone());
                    }
                }
            }
        }
        Kind::ThemisSsl => {
            let mut years: HashMap<i64, Vec<String>> = HashMap::new();
            for &(y, m, d) in dates {
                let dir = format!("{}{:04}/", spec.base, y);
                let entries = years.entry(y).or_insert_with(|| {
                    let mut found = Vec::new();
                    if let Some(body) = super::fetch_text(&dir) {
                        for href in html_hrefs(&body) {
                            if href.ends_with(".cdf") && !href.starts_with('?') {
                                found.push(join_url(&dir, &href));
                            }
                        }
                    }
                    found
                });
                let token = format!("{y:04}{m:02}{d:02}");
                for url in entries.iter() {
                    if url.contains(&token) && seen.insert(url.clone()) {
                        out.push(url.clone());
                    }
                }
            }
        }
        Kind::S3Daily | Kind::S3Monthly => {
            let mut years: HashMap<i64, Vec<String>> = HashMap::new();
            for &(y, m, d) in dates {
                if !years.contains_key(&y) {
                    let prefix = format!("{}{:04}/", spec.base, y);
                    years.insert(y, s3_keys(&prefix));
                }
                let token = if spec.kind == Kind::S3Monthly {
                    format!("{y:04}{m:02}")
                } else {
                    format!("{y:04}{m:02}{d:02}")
                };
                let best = years.get(&y).and_then(|keys| {
                    keys.iter()
                        .filter(|k| {
                            k.rsplit('/')
                                .next()
                                .is_some_and(|n| n.contains(&token) && n.ends_with(".cdf"))
                        })
                        .max()
                        .cloned()
                });
                if let Some(key) = best {
                    let url = format!("https://gov-nasa-hdrl-data1.s3.amazonaws.com/{key}");
                    if seen.insert(url.clone()) {
                        out.push(url);
                    }
                }
            }
        }
        Kind::SaberGats => {
            for &(y, m, d) in dates {
                let Some(doy) = day_of_year(y, m, d) else {
                    continue;
                };
                let dir = format!("{}{:04}/{:03}/", spec.base, y, doy);
                let Some(body) = super::fetch_text(&dir) else {
                    continue;
                };
                let mut best: HashMap<String, (String, String)> = HashMap::new();
                for href in html_hrefs(&body) {
                    if !href.ends_with(".nc") || href.starts_with('?') {
                        continue;
                    }
                    let stem = href.trim_end_matches(".nc");
                    let Some(cut) = stem.rfind('_') else {
                        continue;
                    };
                    let base = &stem[..cut];
                    let ver = &stem[cut + 1..];
                    let take = match best.get(base) {
                        Some((_, old)) => ver > old.as_str(),
                        None => true,
                    };
                    if take {
                        best.insert(base.to_string(), (ver.to_string(), href.clone()));
                    }
                }
                for (_, (_, href)) in best {
                    let url = join_url(&dir, &href);
                    if seen.insert(url.clone()) {
                        out.push(url);
                    }
                }
            }
        }
    }
    out
}

fn find_var3<'a>(file: &'a CdfFile, name: &str) -> Option<&'a CdfVar> {
    if let Some(v) = file.var(name) {
        return Some(v);
    }
    let lower = name.to_ascii_lowercase();
    if let Some(v) = file.vars.iter().find(|v| v.name.eq_ignore_ascii_case(name)) {
        return Some(v);
    }
    file.vars
        .iter()
        .filter(|v| {
            let n = v.name.to_ascii_lowercase();
            n.ends_with(&lower) || n.contains(&lower)
        })
        .min_by_key(|v| v.name.len())
}

fn find_var25<'a>(file: &'a Cdf25File, name: &str) -> Option<&'a Cdf25Var> {
    if let Some(v) = file.var(name) {
        return Some(v);
    }
    let lower = name.to_ascii_lowercase();
    if let Some(v) = file.vars.iter().find(|v| v.name.eq_ignore_ascii_case(name)) {
        return Some(v);
    }
    file.vars
        .iter()
        .filter(|v| {
            let n = v.name.to_ascii_lowercase();
            n.ends_with(&lower) || n.contains(&lower)
        })
        .min_by_key(|v| v.name.len())
}

fn epoch_var3<'a>(file: &'a CdfFile, hints: &[&str]) -> Option<&'a CdfVar> {
    for h in hints {
        if let Some(v) = file.var(h)
            && is_epoch_type(v.data_type)
        {
            return Some(v);
        }
    }
    file.vars
        .iter()
        .find(|v| is_epoch_type(v.data_type) && v.name.to_ascii_lowercase().contains("epoch"))
        .or_else(|| file.vars.iter().find(|v| is_epoch_type(v.data_type)))
}

fn epoch_var25<'a>(file: &'a Cdf25File, hints: &[&str]) -> Option<&'a Cdf25Var> {
    for h in hints {
        if let Some(v) = file.var(h)
            && is_epoch_type(v.data_type)
        {
            return Some(v);
        }
    }
    file.vars
        .iter()
        .find(|v| is_epoch_type(v.data_type) && v.name.to_ascii_lowercase().contains("epoch"))
        .or_else(|| file.vars.iter().find(|v| is_epoch_type(v.data_type)))
}

fn resolve3<'a>(file: &'a CdfFile, col: &ColSpec) -> Option<(&'a CdfVar, usize)> {
    for &(name, sub) in col.opts {
        if let Some(var) = find_var3(file, name) {
            let i = match sub {
                Some(index) => index,
                None => 0usize,
            };
            if i < file.num_values(var) {
                return Some((var, i));
            }
        }
    }
    None
}

fn resolve25<'a>(file: &'a Cdf25File, col: &ColSpec) -> Option<(&'a Cdf25Var, usize)> {
    for &(name, sub) in col.opts {
        if let Some(var) = find_var25(file, name) {
            let i = match sub {
                Some(index) => index,
                None => 0usize,
            };
            if i < file.num_values(var) {
                return Some((var, i));
            }
        }
    }
    None
}

fn collect_cdf3(
    bytes: &[u8],
    spec: &Spec,
    tmin: f64,
    tmax: f64,
    out: &mut Vec<(f64, f64, u32)>,
) -> bool {
    let Ok(file) = CdfFile::parse(bytes) else {
        return false;
    };
    let Some(tv) = epoch_var3(&file, spec.time_hints) else {
        eprintln!("archive: no CDF3 epoch variable");
        return false;
    };
    let Ok(times) = file.epoch_map(bytes, tv) else {
        return false;
    };
    let mut added = false;
    for (comp, col) in spec.cols.iter().enumerate() {
        let Some((var, sub)) = resolve3(&file, col) else {
            eprintln!("archive: CDF3 variable absent for column {}", comp + 1);
            continue;
        };
        let Ok(records) = file.var_records(bytes, var) else {
            continue;
        };
        for (rec, vals) in records {
            let Some(&t) = times.get(&rec) else {
                continue;
            };
            if t < tmin - 1.0 || t > tmax + 1.0 {
                continue;
            }
            let Some(&v) = vals.get(sub) else {
                continue;
            };
            if !value_present(v) {
                continue;
            }
            out.push((t, v, comp as u32));
            added = true;
        }
    }
    added
}

fn collect_cdf25(
    bytes: &[u8],
    spec: &Spec,
    tmin: f64,
    tmax: f64,
    out: &mut Vec<(f64, f64, u32)>,
) -> bool {
    let Ok(file) = Cdf25File::parse(bytes) else {
        return false;
    };
    let Some(tv) = epoch_var25(&file, spec.time_hints) else {
        eprintln!("archive: no CDF2.5/2.6 epoch variable");
        return false;
    };
    let Ok(times) = file.var_records(bytes, tv) else {
        return false;
    };
    let mut added = false;
    for (comp, col) in spec.cols.iter().enumerate() {
        let Some((var, sub)) = resolve25(&file, col) else {
            eprintln!(
                "archive: CDF2.5/2.6 variable absent for column {}",
                comp + 1
            );
            continue;
        };
        let Ok(records) = file.var_records(bytes, var) else {
            continue;
        };
        for (i, vals) in records.iter().enumerate() {
            let Some(t) = times.get(i).and_then(|r| r.first()).copied() else {
                continue;
            };
            if t < tmin - 1.0 || t > tmax + 1.0 {
                continue;
            }
            let Some(&v) = vals.get(sub) else {
                continue;
            };
            if !value_present(v) {
                continue;
            }
            out.push((t, v, comp as u32));
            added = true;
        }
    }
    added
}

fn collect_saber(bytes: &[u8], tmin: f64, tmax: f64, out: &mut Vec<(f64, f64, u32)>) -> bool {
    let Ok(file) = NetcdfFile::parse(bytes) else {
        return false;
    };
    let Some(time) = file.values_numeric(bytes, "time") else {
        return false;
    };
    let Some(dates) = file.values_numeric(bytes, "date") else {
        return false;
    };
    let Some(ktemp) = file.values_numeric(bytes, "ktemp") else {
        return false;
    };
    let Some(kvar) = file.var("ktemp") else {
        return false;
    };
    let Ok(shape) = file.var_shape(kvar) else {
        return false;
    };
    let n_alt = match shape.last() {
        Some(&n) if n > 0 => n as usize,
        _ => return false,
    };
    let n_event = if !dates.is_empty() {
        dates.len()
    } else if !shape.is_empty() {
        shape[0] as usize
    } else {
        time.len() / n_alt
    };
    let fill = file.fill_value("ktemp");
    let mut added = false;
    for e in 0..n_event {
        let Some(&dval) = dates.get(e) else {
            continue;
        };
        if !dval.is_finite() {
            continue;
        }
        let di = dval.round() as i64;
        let y = di / 1000;
        let doy = di % 1000;
        if !(1900..2200).contains(&y) || !(1..=366).contains(&doy) {
            continue;
        }
        let Some(jan1) = omegaflow::lsk::days_from_civil(y, 1, 1) else {
            continue;
        };
        let day0 = jan1 + doy - 1;
        for a in 0..n_alt {
            let idx = e * n_alt + a;
            let t_ms = if time.len() == n_event * n_alt {
                time[idx]
            } else if time.len() == n_event {
                time[e]
            } else if time.len() == n_alt {
                time[a]
            } else {
                continue;
            };
            let Some(&val) = ktemp.get(idx) else {
                continue;
            };
            if !t_ms.is_finite()
                || !val.is_finite()
                || !value_present(val)
                || fill.is_some_and(|f| (val - f).abs() < 1e-6)
            {
                continue;
            }
            let t = day0 as f64 * 86400.0 + t_ms / 1000.0;
            if t < tmin - 1.0 || t > tmax + 1.0 {
                continue;
            }
            out.push((t, val, a as u32));
            added = true;
        }
    }
    added
}

fn collect_file(
    bytes: &[u8],
    spec: &Spec,
    tmin: f64,
    tmax: f64,
    out: &mut Vec<(f64, f64, u32)>,
) -> bool {
    if bytes.starts_with(&[0xcd, 0xf3, 0x00, 0x01]) || bytes.starts_with(&[0xcd, 0xf3]) {
        return collect_cdf3(bytes, spec, tmin, tmax, out);
    }
    if collect_cdf3(bytes, spec, tmin, tmax, out) {
        return true;
    }
    collect_cdf25(bytes, spec, tmin, tmax, out)
}

pub fn run(key: &str, args: &[String], out_path: &str, netloc: &str, ci_mode: bool, now: f64) {
    let Some(spec) = spec_for(key) else {
        eprintln!("hapi_emit: archive {key} is not known");
        std::process::exit(2);
    };
    let from = super::arg_value(args, "--from").map(|s| super::resolve(&s, now));
    let to = super::arg_value(args, "--to").map(|s| super::resolve(&s, now));
    let (Some(from), Some(to)) = (from, to) else {
        eprintln!("hapi_emit: archive needs --from and --to");
        std::process::exit(2);
    };
    let (Some(tmin), Some(tmax)) = (super::parse_time(&from), super::parse_time(&to)) else {
        eprintln!("hapi_emit: archive window is not ISO time");
        std::process::exit(2);
    };
    let dates = date_list(tmin, tmax);
    let urls = archive_urls(&spec, &dates);
    let mut recs: Vec<(f64, f64, u32)> = Vec::new();
    let mut seen = HashSet::new();
    for url in urls {
        if !seen.insert(url.clone()) {
            continue;
        }
        let Some(bytes) = fetch_bytes(&url) else {
            continue;
        };
        let ok = if spec.kind == Kind::SaberGats {
            collect_saber(&bytes, tmin, tmax, &mut recs)
        } else {
            collect_file(&bytes, &spec, tmin, tmax, &mut recs)
        };
        if ok {
            eprintln!("archive {key}: {url}");
        }
    }
    if recs.is_empty() {
        eprintln!(
            "hapi_emit: archive {key} carried no sample — the TSV stays unwritten (0 honored)"
        );
        std::process::exit(1);
    }
    let nchan = match spec.nchan {
        Some(n) => n,
        None => spec.cols.len() as u32,
    };
    let Some(text) = write_tsv(&recs) else {
        eprintln!(
            "hapi_emit: archive {key}: records carry no finite value — the TSV stays unwritten"
        );
        std::process::exit(1);
    };
    if let Err(e) = std::fs::write(out_path, &text) {
        eprintln!("hapi_emit: write {out_path}: {e}");
        std::process::exit(1);
    }
    eprintln!(
        "hapi_emit: archive {key}: {} values, {} channels, {} bytes",
        recs.len(),
        nchan,
        text.len()
    );
    if ci_mode && !netloc.is_empty() {
        omegaflow::cdn::keep_local(netloc, out_path);
    }
}
