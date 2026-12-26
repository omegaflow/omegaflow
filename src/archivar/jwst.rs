use crate::archivar::fits::{FitsHeader, FitsImage, FitsTable};
use crate::archivar::types::C_LIGHT;
use crate::lsk::{LeapSeconds, days_from_civil};
use std::collections::{HashMap, HashSet};

pub const JWST_REDSHIFT_ABSENT: f64 = 0.0;
pub const JWST_Z_ABSENT: u8 = 0;
pub const JWST_Z_SPEC: u8 = 1;
pub const JWST_Z_PHOT: u8 = 2;
pub const JWST_Z_PAPER: u8 = 3;

pub const JY_TO_W_M2_HZ: f64 = 1e-26;
pub const JWST_CSV_HEADER: &str = "obs_id,host,ra_deg,dec_deg,plx_mas,epoch_tdb,redshift,z_kind,freq_hz,bin_width_hz,flux_w_m2_hz";
const JADES_META_EXTNAME: &str = "Obs_info";
const JADES_LINE_EXTNAME: &str = "R100_5pix";
const JADES_LINE_EXTNAME_FALLBACK: &str = "R1000_5pix";
const JADES_Z_SPEC_COLUMN: &str = "z_Spec";
const JADES_Z_PHOT_COLUMN: &str = "z_phot";
const JADES_Z_PAPER_COLUMN: &str = "z_paper";
const ANGSTROM_M: f64 = 1e-10;
const ERG_CM2_TO_W_M2: f64 = 1e-23;

#[derive(Clone, Debug, PartialEq)]
pub struct JwstSpectrum {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub plx_mas: f64,
    pub epoch_tdb: f64,
    pub host: String,
    pub obs_id: String,
    pub redshift: f64,
    pub z_kind: u8,
    pub bins: Vec<(f64, f64, f64)>,
}

pub fn bins_from_jwst_rows(rows: &[(f64, f64)]) -> Vec<(f64, f64, f64)> {
    let valid =
        |&(lam, flux): &(f64, f64)| lam.is_finite() && flux.is_finite() && lam > 0.0 && flux > 0.0;
    let mut out = Vec::new();
    for (i, &(lam_um, flux_jy)) in rows.iter().enumerate() {
        if !valid(&(lam_um, flux_jy)) {
            continue;
        }
        let lam_m = lam_um * 1e-6;
        let freq = C_LIGHT / lam_m;
        let prev_nu = rows[..i]
            .iter()
            .rev()
            .find(|r| valid(r))
            .map(|&(l, _)| C_LIGHT / (l * 1e-6));
        let next_nu = rows[i + 1..]
            .iter()
            .find(|r| valid(r))
            .map(|&(l, _)| C_LIGHT / (l * 1e-6));
        let bin_width = match (prev_nu, next_nu) {
            (Some(hi), Some(lo)) => (hi - lo) * 0.5,
            (Some(hi), None) => (hi - freq).abs(),
            (None, Some(lo)) => (freq - lo).abs(),
            (None, None) => 0.0,
        };
        out.push((freq, bin_width, flux_jy * JY_TO_W_M2_HZ));
    }
    out
}

#[derive(Debug)]
pub struct TablePickup {
    pub axis: Vec<f64>,
    pub flux_rows: Vec<Vec<f64>>,
    pub dq_rows: Vec<Option<Vec<i64>>>,
}

pub fn collect_table(t: &FitsTable, bytes: &[u8]) -> Option<TablePickup> {
    let wl_col = t.column("WAVELENGTH")?;
    let flux_col = t.column("FLUX")?;
    let dq_col = t.column("DQ");
    if wl_col.repeat <= 1 {
        let mut axis = Vec::with_capacity(t.n_rows);
        let mut flux = Vec::with_capacity(t.n_rows);
        let mut dq_row: Option<Vec<i64>> = None;
        for r in 0..t.n_rows {
            axis.push(t.cell_f64(bytes, r, wl_col)?);
            flux.push(t.cell_f64(bytes, r, flux_col)?);
            if let Some(c) = dq_col {
                dq_row
                    .get_or_insert_with(|| Vec::with_capacity(t.n_rows))
                    .push(t.cell_i64(bytes, r, c)?);
            }
        }
        return Some(TablePickup {
            axis,
            flux_rows: vec![flux],
            dq_rows: vec![dq_row],
        });
    }
    let mut axis: Option<Vec<f64>> = None;
    let mut flux_rows = Vec::with_capacity(t.n_rows);
    let mut dq_rows = Vec::with_capacity(t.n_rows);
    for r in 0..t.n_rows {
        let wl = t.cell_array_f64(bytes, r, wl_col)?;
        let flux = t.cell_array_f64(bytes, r, flux_col)?;
        if wl.len() != flux.len() || wl.is_empty() {
            return None;
        }
        let dq = match dq_col {
            Some(c) => {
                let d = t.cell_array_i64(bytes, r, c)?;
                if d.len() != wl.len() {
                    return None;
                }
                Some(d)
            }
            None => None,
        };
        match &axis {
            None => axis = Some(wl),
            Some(a) => {
                if a.len() != wl.len() {
                    return None;
                }
                for (x, y) in a.iter().zip(wl.iter()) {
                    if (x - y).abs() / x.max(1e-30) > 1e-9 {
                        return None;
                    }
                }
            }
        }
        flux_rows.push(flux);
        dq_rows.push(dq);
    }
    Some(TablePickup {
        axis: axis?,
        flux_rows,
        dq_rows,
    })
}

fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = vals.len();
    if n % 2 == 1 {
        vals[n / 2]
    } else {
        (vals[n / 2 - 1] + vals[n / 2]) * 0.5
    }
}

pub fn reduce_table(pickup: TablePickup, name: &str) -> Option<Vec<(f64, f64)>> {
    let n = pickup.axis.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let wl = pickup.axis[i];
        if !wl.is_finite() || wl <= 0.0 {
            continue;
        }
        let mut vals = Vec::with_capacity(pickup.flux_rows.len());
        for (r, f) in pickup.flux_rows.iter().enumerate() {
            if let Some(Some(dq)) = pickup.dq_rows.get(r)
                && dq[i] & 1 != 0
            {
                continue;
            }
            let v = f[i];
            if v.is_finite() && v > 0.0 {
                vals.push(v);
            }
        }
        if vals.is_empty() {
            continue;
        }
        out.push((wl, median(&mut vals)));
    }
    if out.is_empty() {
        eprintln!("{}: no valid bins — the spectrum stays void", name);
        return None;
    }
    Some(out)
}

pub fn fits_spectrum_rows(bytes: &[u8], name: &str) -> Option<Vec<(f64, f64)>> {
    let mut off = 0usize;
    if let Some((_, data_end)) = FitsHeader::parse(bytes, 0) {
        off = data_end;
    }
    let mut all: Vec<(f64, f64)> = Vec::new();
    while off + 80 <= bytes.len() {
        let Some((t, next)) = FitsTable::parse(bytes, off) else {
            break;
        };
        if let Some(pickup) = collect_table(&t, bytes)
            && let Some(reduced) = reduce_table(pickup, name)
        {
            all.extend(reduced);
        }
        off = next;
    }
    if all.is_empty() {
        None
    } else {
        all.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Some(all)
    }
}

fn csv_field(text: &str) -> String {
    if text.contains(',') || text.contains('"') || text.contains('\n') || text.contains('\r') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

pub fn write_jwst_csv(specs: &[JwstSpectrum]) -> Option<String> {
    let mut out = String::new();
    out.push_str(JWST_CSV_HEADER);
    out.push('\n');
    for s in specs {
        if !s.ra_deg.is_finite()
            || !s.dec_deg.is_finite()
            || !s.plx_mas.is_finite()
            || !s.epoch_tdb.is_finite()
            || !s.redshift.is_finite()
        {
            return None;
        }
        if s.bins.is_empty() {
            out.push_str(&format!(
                "{},{},{},{},{},{},{},{},,,\n",
                csv_field(&s.obs_id),
                csv_field(&s.host),
                s.ra_deg,
                s.dec_deg,
                s.plx_mas,
                s.epoch_tdb,
                s.redshift,
                s.z_kind
            ));
            continue;
        }
        for &(freq, bin_width, val) in &s.bins {
            if !freq.is_finite() || !bin_width.is_finite() || !val.is_finite() {
                return None;
            }
            out.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{},{}\n",
                csv_field(&s.obs_id),
                csv_field(&s.host),
                s.ra_deg,
                s.dec_deg,
                s.plx_mas,
                s.epoch_tdb,
                s.redshift,
                s.z_kind,
                freq,
                bin_width,
                val
            ));
        }
    }
    Some(out)
}

fn parse_csv_f64(text: &str) -> Option<f64> {
    let value = text.trim().parse::<f64>().ok()?;
    if value.is_finite() { Some(value) } else { None }
}

pub fn parse_jwst_csv(text: &str) -> Option<Vec<JwstSpectrum>> {
    let mut lines = text.lines();
    let header = lines.next()?.trim_end_matches('\r');
    if header != JWST_CSV_HEADER {
        return None;
    }
    let mut specs: Vec<JwstSpectrum> = Vec::new();
    let mut saw_row = false;
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let fields = crate::archivar::extract::split_csv_line(line);
        if fields.len() != 11 {
            return None;
        }
        let obs_id = fields[0].clone();
        let host = fields[1].clone();
        let ra_deg = parse_csv_f64(&fields[2])?;
        let dec_deg = parse_csv_f64(&fields[3])?;
        let plx_mas = parse_csv_f64(&fields[4])?;
        let epoch_tdb = parse_csv_f64(&fields[5])?;
        let redshift = parse_csv_f64(&fields[6])?;
        let z_kind = fields[7].trim().parse::<u8>().ok()?;
        let freq_text = fields[8].trim();
        let width_text = fields[9].trim();
        let val_text = fields[10].trim();
        let bin = if freq_text.is_empty() && width_text.is_empty() && val_text.is_empty() {
            None
        } else {
            Some((
                parse_csv_f64(freq_text)?,
                parse_csv_f64(width_text)?,
                parse_csv_f64(val_text)?,
            ))
        };
        let same = match specs.last() {
            Some(s) => {
                s.obs_id == obs_id
                    && s.host == host
                    && s.ra_deg == ra_deg
                    && s.dec_deg == dec_deg
                    && s.plx_mas == plx_mas
                    && s.epoch_tdb == epoch_tdb
                    && s.redshift == redshift
                    && s.z_kind == z_kind
            }
            None => false,
        };
        if !same {
            specs.push(JwstSpectrum {
                ra_deg,
                dec_deg,
                plx_mas,
                epoch_tdb,
                host,
                obs_id,
                redshift,
                z_kind,
                bins: Vec::new(),
            });
        }
        if let Some(bin) = bin
            && let Some(spec) = specs.last_mut()
        {
            spec.bins.push(bin);
        }
        saw_row = true;
    }
    if saw_row { Some(specs) } else { None }
}

pub fn mjd_to_unix(mjd: f64) -> f64 {
    (mjd - 40587.0) * 86400.0
}

pub const JWST_LEDGER: &str = "ledger.tsv";
pub const JWST_SIDECAR_DIR: &str = "sidecars";

pub fn sidecar_path(workdir: &std::path::Path, obs_id: &str) -> std::path::PathBuf {
    workdir
        .join(JWST_SIDECAR_DIR)
        .join(format!("{}.csv", obs_id))
}

pub fn ledger_done(workdir: &std::path::Path) -> std::collections::HashSet<String> {
    let mut done = std::collections::HashSet::new();
    if let Ok(body) = std::fs::read_to_string(workdir.join(JWST_LEDGER)) {
        for line in body.lines() {
            if let Some((obs_id, _)) = line.split_once('\t')
                && !obs_id.is_empty()
            {
                done.insert(obs_id.to_string());
            }
        }
    }
    done
}

fn append_fsync(path: &std::path::Path, bytes: &[u8]) -> bool {
    use std::io::Write;
    let f = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut f = f;
    if f.write_all(bytes).is_err() {
        return false;
    }
    f.sync_all().is_ok()
}

pub fn ledger_append(
    workdir: &std::path::Path,
    obs_id: &str,
    host: &str,
    n_bins: usize,
    epoch: f64,
) -> bool {
    let line = format!("{}\t{}\t{}\t{}\n", obs_id, host, n_bins, epoch);
    append_fsync(&workdir.join(JWST_LEDGER), line.as_bytes())
}

pub fn write_sidecar(workdir: &std::path::Path, spec: &JwstSpectrum) -> bool {
    let dir = workdir.join(JWST_SIDECAR_DIR);
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let Some(csv) = write_jwst_csv(std::slice::from_ref(spec)) else {
        return false;
    };
    let target = sidecar_path(workdir, &spec.obs_id);
    let tmp = dir.join(format!("{}.tmp", spec.obs_id));
    if std::fs::write(&tmp, csv.as_bytes()).is_err() {
        return false;
    }
    if let Ok(f) = std::fs::File::open(&tmp) {
        let _ = f.sync_all();
    }
    if std::fs::rename(&tmp, &target).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

pub fn finalize_workdir(workdir: &std::path::Path) -> Option<String> {
    let dir = workdir.join(JWST_SIDECAR_DIR);
    let mut specs: Vec<JwstSpectrum> = Vec::new();
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("csv") {
            continue;
        }
        let text = std::fs::read_to_string(&path).ok()?;
        specs.extend(parse_jwst_csv(&text)?);
    }
    if specs.is_empty() {
        return None;
    }
    specs.sort_by(|a, b| a.obs_id.cmp(&b.obs_id));
    write_jwst_csv(&specs)
}

pub struct X1dMeta {
    pub rows: Vec<(f64, f64)>,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub epoch_mjd: f64,
    pub host: String,
    pub obs_id_primary: Option<String>,
}

pub fn x1d_meta(bytes: &[u8], label: &str) -> Option<X1dMeta> {
    let (primary, mut off) = FitsHeader::parse(bytes, 0)?;
    let mut ra = primary.f64("TARG_RA");
    let mut dec = primary.f64("TARG_DEC");
    let mut rows: Option<Vec<(f64, f64)>> = None;
    while off + 80 <= bytes.len() {
        let Some((hdr, _)) = FitsHeader::parse(bytes, off) else {
            break;
        };
        if hdr.value("XTENSION") == Some("'BINTABLE'") {
            let Some((t, next)) = FitsTable::parse(bytes, off) else {
                break;
            };
            if t.column("WAVELENGTH").is_some() {
                if let Some(v) = hdr.f64("SRCRA") {
                    ra = Some(v);
                }
                if let Some(v) = hdr.f64("SRCDEC") {
                    dec = Some(v);
                }
                if rows.is_none() {
                    rows = collect_table(&t, bytes).and_then(|p| reduce_table(p, label));
                }
            }
            off = next;
        } else {
            let Some((_img, next)) = FitsImage::parse(bytes, off) else {
                break;
            };
            off = next;
        }
    }
    let ra_deg = ra?;
    let dec_deg = dec?;
    let epoch_mjd = primary
        .f64("MJD-AVG")
        .or_else(|| primary.f64("EXPMID"))
        .or_else(|| primary.f64("MJD-OBS"))
        .or_else(|| primary.f64("EXPSTART"))?;
    let host = primary
        .str_unescaped("HLSPTARG")
        .or_else(|| primary.str_unescaped("TARGPROP"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let obs_id_primary = primary
        .str_unescaped("OBS_ID")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(X1dMeta {
        rows: rows?,
        ra_deg,
        dec_deg,
        epoch_mjd,
        host,
        obs_id_primary,
    })
}

pub fn parse_x1d_fits(bytes: &[u8], label: &str, lsk: &LeapSeconds) -> Option<JwstSpectrum> {
    let meta = x1d_meta(bytes, label)?;
    let epoch_tdb = lsk.unix_to_tdb(mjd_to_unix(meta.epoch_mjd))?;
    let bins = bins_from_jwst_rows(&meta.rows);
    if bins.is_empty() {
        return None;
    }
    Some(JwstSpectrum {
        ra_deg: meta.ra_deg,
        dec_deg: meta.dec_deg,
        plx_mas: 0.0,
        epoch_tdb,
        host: meta.host,
        obs_id: match meta.obs_id_primary {
            Some(id) => id,
            None => label.to_string(),
        },
        redshift: JWST_REDSHIFT_ABSENT,
        z_kind: JWST_Z_ABSENT,
        bins,
    })
}

fn jades_clean_id(raw: &str) -> String {
    raw.trim_end_matches('\0').trim().to_string()
}

fn jades_parse_ymd(text: &str) -> Option<(i64, i64, i64)> {
    let mut parts = text.split('-');
    let y = parts.next()?.parse::<i64>().ok()?;
    let m = parts.next()?.parse::<i64>().ok()?;
    let d = parts.next()?.parse::<i64>().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

fn jades_line_angstrom(name: &str) -> Option<f64> {
    let last = name.rsplit('_').next()?;
    let digits = last.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    digits.parse::<f64>().ok().filter(|v| *v > 0.0)
}

fn jades_tables(bytes: &[u8]) -> Vec<(String, FitsTable)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 80 <= bytes.len() {
        let Some((header, _)) = FitsHeader::parse(bytes, off) else {
            break;
        };
        if header.value("XTENSION") == Some("'BINTABLE'") {
            let Some((table, next)) = FitsTable::parse(bytes, off) else {
                break;
            };
            let name = match header.str_unescaped("EXTNAME") {
                Some(v) => v,
                None => String::new(),
            };
            out.push((name.trim().to_string(), table));
            if next <= off {
                break;
            }
            off = next;
        } else {
            let Some((_image, next)) = FitsImage::parse(bytes, off) else {
                break;
            };
            if next <= off {
                break;
            }
            off = next;
        }
    }
    out
}

fn jades_line_bins(bytes: &[u8], line: &FitsTable, row: usize) -> Vec<(f64, f64, f64)> {
    let mut bins = Vec::new();
    for c in &line.columns {
        let Some(token) = c.name.strip_suffix("_flux") else {
            continue;
        };
        let Some(lam_ang) = jades_line_angstrom(token) else {
            continue;
        };
        let Some(flux) = line.cell_f64(bytes, row, c) else {
            continue;
        };
        if !flux.is_finite() || flux <= 0.0 {
            continue;
        }
        let freq = C_LIGHT / (lam_ang * ANGSTROM_M);
        bins.push((freq, 0.0, flux * ERG_CM2_TO_W_M2));
    }
    bins
}

pub fn parse_jades_fits(
    bytes: &[u8],
    lsk: &LeapSeconds,
    limit: usize,
) -> Option<Vec<JwstSpectrum>> {
    let tables = jades_tables(bytes);
    let meta = tables
        .iter()
        .find(|(n, _)| n == JADES_META_EXTNAME)
        .map(|(_, t)| t)?;
    let line = tables
        .iter()
        .find(|(n, _)| n == JADES_LINE_EXTNAME)
        .or_else(|| {
            tables
                .iter()
                .find(|(n, _)| n == JADES_LINE_EXTNAME_FALLBACK)
        })
        .map(|(_, t)| t)?;
    let uid_c = meta.column("Unique_ID")?;
    let ra_c = meta.column("RA_TARG")?;
    let dec_c = meta.column("Dec_TARG")?;
    let date_c = meta.column("ObsDate")?;
    let line_uid_c = line.column("Unique_ID")?;
    let z_arms = [
        (meta.column(JADES_Z_SPEC_COLUMN), JWST_Z_SPEC),
        (meta.column(JADES_Z_PHOT_COLUMN), JWST_Z_PHOT),
        (meta.column(JADES_Z_PAPER_COLUMN), JWST_Z_PAPER),
    ];
    let mut line_row_of: HashMap<String, usize> = HashMap::new();
    for r in 0..line.n_rows {
        if let Some(uid) = line.cell_str(bytes, r, line_uid_c) {
            line_row_of
                .entry(jades_clean_id(uid))
                .or_insert(r);
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for r in 0..meta.n_rows {
        if out.len() >= limit {
            break;
        }
        let Some(uid) = meta.cell_str(bytes, r, uid_c).map(jades_clean_id) else {
            continue;
        };
        if uid.is_empty() || !seen.insert(uid.clone()) {
            continue;
        }
        let (Some(ra), Some(dec)) = (
            meta.cell_f64(bytes, r, ra_c),
            meta.cell_f64(bytes, r, dec_c),
        ) else {
            continue;
        };
        if !(ra.is_finite() && dec.is_finite())
            || !(0.0..360.0).contains(&ra)
            || !(-90.0..=90.0).contains(&dec)
        {
            continue;
        }
        let Some(date) = meta.cell_str(bytes, r, date_c) else {
            continue;
        };
        let Some((y, m, d)) = jades_parse_ymd(date) else {
            continue;
        };
        let Some(day) = days_from_civil(y, m, d) else {
            continue;
        };
        let Some(epoch_tdb) = lsk.unix_to_tdb(day as f64 * 86400.0) else {
            continue;
        };
        let Some(line_row) = line_row_of.get(&uid).copied() else {
            continue;
        };
        let (redshift, z_kind) = match z_arms.iter().find_map(|(col, kind)| {
            col.and_then(|c| meta.cell_f64(bytes, r, c))
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| (v, *kind))
        }) {
            Some(v) => v,
            None => (JWST_REDSHIFT_ABSENT, JWST_Z_ABSENT),
        };
        let bins = jades_line_bins(bytes, line, line_row);
        if bins.is_empty() {
            continue;
        }
        out.push(JwstSpectrum {
            ra_deg: ra,
            dec_deg: dec,
            plx_mas: 0.0,
            epoch_tdb,
            host: uid.clone(),
            obs_id: uid,
            redshift,
            z_kind,
            bins,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn parse_jwst_source(bytes: &[u8]) -> Option<Vec<JwstSpectrum>> {
    if let Ok(text) = std::str::from_utf8(bytes)
        && text.lines().next().map(str::trim_end) == Some(JWST_CSV_HEADER)
    {
        return parse_jwst_csv(text);
    }
    if bytes.starts_with(b"SIMPLE") {
        let lsk = crate::archivar::membrane::embedded_lsk()?;
        if let Some(specs) = parse_jades_fits(bytes, &lsk, usize::MAX) {
            return Some(specs);
        }
        if let Some(spec) = parse_x1d_fits(bytes, "jwst_x1d", &lsk) {
            return Some(vec![spec]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(host: &str, obs_id: &str) -> JwstSpectrum {
        JwstSpectrum {
            ra_deg: 217.32673,
            dec_deg: -3.4445,
            plx_mas: 4.6,
            epoch_tdb: 8.4e8,
            host: host.to_string(),
            obs_id: obs_id.to_string(),
            redshift: JWST_REDSHIFT_ABSENT,
            z_kind: JWST_Z_ABSENT,
            bins: vec![(2.5e14, 1.0e13, 4.2e-24), (2.6e14, 1.0e13, 4.0e-24)],
        }
    }

    #[test]
    fn jwst_csv_roundtrip_preserves_measured_values() {
        let specs = vec![
            spec("WASP-39", "jw01366-o001_t001_niriss"),
            spec("K2-18", "jw02722"),
        ];
        let csv = write_jwst_csv(&specs).unwrap();
        assert!(csv.starts_with(JWST_CSV_HEADER));
        let parsed = parse_jwst_csv(&csv).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].host, "WASP-39");
        assert_eq!(parsed[0].obs_id, "jw01366-o001_t001_niriss");
        assert_eq!(parsed[0].plx_mas, 4.6);
        assert_eq!(parsed[0].ra_deg, 217.32673);
        assert_eq!(parsed[0].dec_deg, -3.4445);
        assert_eq!(parsed[0].epoch_tdb, 8.4e8);
        assert_eq!(parsed[0].redshift, JWST_REDSHIFT_ABSENT);
        assert_eq!(parsed[0].z_kind, JWST_Z_ABSENT);
        assert_eq!(parsed[0].bins, specs[0].bins);
        assert_eq!(parsed[1].bins, specs[1].bins);
    }

    #[test]
    fn jwst_csv_roundtrip_carries_redshift() {
        let mut s = spec("JADES-GS-z14-0", "gs_z14_0");
        s.redshift = 14.32;
        s.z_kind = JWST_Z_SPEC;
        let csv = write_jwst_csv(&[s]).unwrap();
        let parsed = parse_jwst_csv(&csv).unwrap();
        assert_eq!(parsed[0].redshift, 14.32);
        assert_eq!(parsed[0].z_kind, JWST_Z_SPEC);
    }

    #[test]
    fn jwst_csv_quotes_names_with_commas_and_full_length_obs_ids() {
        let s = spec(
            "HOST, WITH COMMA",
            "jw08017-o001_t001_nirspec_f290lp-g395h-s1600a1-sub2048",
        );
        let csv = write_jwst_csv(&[s]).unwrap();
        assert!(csv.contains("\"HOST, WITH COMMA\""));
        let parsed = parse_jwst_csv(&csv).unwrap();
        assert_eq!(parsed[0].host, "HOST, WITH COMMA");
        assert_eq!(
            parsed[0].obs_id,
            "jw08017-o001_t001_nirspec_f290lp-g395h-s1600a1-sub2048"
        );
    }

    #[test]
    fn jwst_csv_sentinel_holds_absent_redshift() {
        let mut s = spec("WASP-39", "obs");
        s.redshift = -1.0;
        s.z_kind = JWST_Z_ABSENT;
        let csv = write_jwst_csv(&[s]).unwrap();
        let parsed = parse_jwst_csv(&csv).unwrap();
        assert!(parsed[0].redshift <= 0.0);
        assert_eq!(parsed[0].z_kind, JWST_Z_ABSENT);
    }

    #[test]
    fn jwst_csv_refuses_malformed_and_non_finite_rows() {
        assert!(parse_jwst_csv("").is_none());
        assert!(parse_jwst_csv("JWS2\n").is_none());
        assert!(parse_jwst_csv(&format!("{JWST_CSV_HEADER}\nobs,host,1,2,3,4,5,1,6,7\n")).is_none());
        let mut s = spec("WASP-39", "obs");
        s.bins = vec![(2.5e14, 1.0e13, f64::NAN)];
        assert!(write_jwst_csv(&[s]).is_none());
        let mut s2 = spec("WASP-39", "obs");
        s2.bins = vec![(2.5e14, 1.0e13, f64::INFINITY)];
        assert!(write_jwst_csv(&[s2]).is_none());
    }

    #[test]
    fn bins_convert_jy_rows_to_frequency() {
        let rows = [(0.8, 150.0), (1.0, 200.0), (1.2, 250.0)];
        let bins = bins_from_jwst_rows(&rows);
        assert_eq!(bins.len(), 3);
        let (f, w, v) = bins[1];
        assert!((f - C_LIGHT / 1.0e-6).abs() / f < 1e-12);
        assert!((v - 200.0e-26).abs() / v < 1e-12);
        let w_mid = (C_LIGHT / 0.8e-6 - C_LIGHT / 1.2e-6) * 0.5;
        assert!((w - w_mid).abs() / w_mid < 1e-12);
    }

    #[test]
    fn bins_drop_nonpositive_flux_and_bad_lambda() {
        let rows = [
            (1.0, 200.0),
            (2.0, 0.0),
            (3.0, -5.0),
            (4.0, f64::NAN),
            (0.0, 10.0),
            (5.0, 300.0),
        ];
        let bins = bins_from_jwst_rows(&rows);
        assert_eq!(bins.len(), 2);
        assert!(bins.iter().all(|(f, _, v)| f.is_finite() && *v > 0.0));
    }

    #[test]
    fn mjd_midpoint_epoch() {
        assert_eq!(mjd_to_unix(40587.0), 0.0);
        assert!((mjd_to_unix(59786.5) - 1658836800.0).abs() < 1e-9);
    }

    fn fits_card(key: &str, value: &str) -> String {
        format!("{key:<8}= {value:<70}")
    }

    fn pad_fits(mut bytes: Vec<u8>) -> Vec<u8> {
        while bytes.len() % 2880 != 0 {
            bytes.push(b' ');
        }
        bytes
    }

    fn fits_header(cards: &[(&str, &str)]) -> Vec<u8> {
        let mut text = String::new();
        for (k, v) in cards {
            text.push_str(&fits_card(k, v));
        }
        text.push_str(&fits_card("END", ""));
        pad_fits(text.into_bytes())
    }

    fn x1d_fixture() -> Vec<u8> {
        let mut out = fits_header(&[
            ("SIMPLE", "T"),
            ("BITPIX", "8"),
            ("NAXIS", "0"),
            ("EXTEND", "T"),
            ("TARG_RA", "217.32673"),
            ("TARG_DEC", "-3.4445"),
            ("TARGPROP", "'WASP-39'"),
            ("MJD-AVG", "59786.5"),
        ]);
        out.extend_from_slice(&fits_header(&[
            ("XTENSION", "'BINTABLE'"),
            ("BITPIX", "8"),
            ("NAXIS", "2"),
            ("NAXIS1", "16"),
            ("NAXIS2", "2"),
            ("PCOUNT", "0"),
            ("GCOUNT", "1"),
            ("TFIELDS", "2"),
            ("TTYPE1", "'WAVELENGTH'"),
            ("TFORM1", "'D'"),
            ("TTYPE2", "'FLUX'"),
            ("TFORM2", "'D'"),
        ]));
        let mut rows = Vec::new();
        for (wl, flux) in [(0.8f64, 150.0f64), (1.0, 200.0)] {
            rows.extend_from_slice(&wl.to_be_bytes());
            rows.extend_from_slice(&flux.to_be_bytes());
        }
        let mut data = rows;
        while data.len() % 2880 != 0 {
            data.push(0);
        }
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn raw_x1d_fits_parses_measured_rows_in_jy_to_flux_units() {
        let bytes = x1d_fixture();
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let spec = parse_x1d_fits(&bytes, "x1d", &lsk).expect("raw x1d parses");
        assert_eq!(spec.host, "WASP-39");
        assert_eq!(spec.ra_deg, 217.32673);
        assert_eq!(spec.dec_deg, -3.4445);
        assert_eq!(spec.obs_id, "x1d");
        assert!((spec.epoch_tdb - lsk.unix_to_tdb(mjd_to_unix(59786.5)).unwrap()).abs() < 1e-9);
        assert_eq!(spec.bins.len(), 2);
        let (f0, w0, v0) = spec.bins[0];
        assert!((f0 - C_LIGHT / 0.8e-6).abs() / f0 < 1e-12);
        assert!((w0 - (C_LIGHT / 0.8e-6 - C_LIGHT / 1.0e-6)).abs() < 1e-3);
        assert!((v0 - 150.0e-26).abs() / v0 < 1e-12);
        let parsed = parse_jwst_source(&bytes).expect("raw FITS dispatch parses");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].bins.len(), 2);
    }

    fn tmp_workdir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("jwst_test_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sidecar_and_ledger_roundtrip_and_idempotent_finalize() {
        let wd = tmp_workdir("sidecar");
        let s1 = spec("WASP-39", "obs_b");
        let s2 = spec("K2-18", "obs_a");
        assert!(write_sidecar(&wd, &s1));
        assert!(ledger_append(
            &wd,
            &s1.obs_id,
            &s1.host,
            s1.bins.len(),
            s1.epoch_tdb
        ));
        assert!(write_sidecar(&wd, &s2));
        assert!(ledger_append(
            &wd,
            &s2.obs_id,
            &s2.host,
            s2.bins.len(),
            s2.epoch_tdb
        ));
        let done = ledger_done(&wd);
        assert!(done.contains("obs_a") && done.contains("obs_b"));
        let first = finalize_workdir(&wd).unwrap();
        let second = finalize_workdir(&wd).unwrap();
        assert_eq!(first, second, "finalize must be byte-identical");
        let parsed = parse_jwst_csv(&first).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].obs_id, "obs_a", "finalize sorts by obs_id");
        assert_eq!(parsed[1].obs_id, "obs_b");
        assert_eq!(parsed[1].bins, s1.bins);
        let _ = std::fs::remove_dir_all(&wd);
    }

    #[test]
    fn sidecar_without_ledger_line_stays_out_of_done() {
        let wd = tmp_workdir("orphan");
        let s = spec("WASP-39", "orphan_obs");
        assert!(write_sidecar(&wd, &s));
        assert!(
            ledger_done(&wd).is_empty(),
            "a sidecar without a ledger line is re-harvested, never trusted"
        );
        let _ = std::fs::remove_dir_all(&wd);
    }

    #[test]
    fn empty_workdir_finalizes_void() {
        let wd = tmp_workdir("empty");
        assert!(finalize_workdir(&wd).is_none());
        let _ = std::fs::remove_dir_all(&wd);
    }
}
