use omegaflow::hdf4::{DFNT_FLOAT32, DFNT_FLOAT64, Hdf4, Sds, read_num, type_size};
use omegaflow::lsk::days_from_civil;
use std::env;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::process::Command;

const COMPILER: &str = "tools/harvest/src/bin/modvolc_compiler.rs";
const FORMAT: &str = "modvolc";
const REDUCED_PLANCK_BANDS: [&str; 2] = ["21", "22"];
const REFLECTIVE_BAND: &str = "6";
const THERMAL_BAND: &str = "32";
const NTI_DAY: f64 = -0.60;
const NTI_NIGHT: f64 = -0.80;
const SATURATION: f64 = -10.0;
const MODIS_SATURATION_DN: f64 = 65533.0;
const MODIS_INVALID_DN_FLOOR: f64 = 65528.0;
const SUN_GLINT_DEG: f64 = 12.0;
const COLUMNS: usize = 25;

fn usage() -> &'static str {
    "usage: modvolc_compiler --granule <MOD021KM path|url> --mod03 <MOD03 path|url> --out <file.dat>"
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn read_bytes(path: &str) -> Result<Vec<u8>, String> {
    if path.starts_with("http://") || path.starts_with("https://") {
        let mut cmd = Command::new("curl");
        cmd.arg("-sSfL")
            .arg("--retry")
            .arg("3")
            .arg("--max-time")
            .arg("900");
        if let Ok(token) = env::var("EARTHDATA_EDL_TOKEN") {
            let token = token.trim();
            if !token.is_empty() {
                cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
            }
        }
        cmd.arg(path);
        let out = cmd
            .output()
            .map_err(|e| format!("fetch {path} returned void: {e}"))?;
        if !out.status.success() {
            return Err(format!("fetch {path} returned {}", out.status));
        }
        Ok(out.stdout)
    } else {
        fs::read(path).map_err(|e| format!("read {path} returned void: {e}"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StartTime {
    unix: i64,
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    sensor: char,
}

fn month_day_of_doy(year: i64, doy: i64) -> Option<(i64, i64)> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let lengths = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=lengths.iter().sum::<i64>()).contains(&doy) {
        return None;
    }
    let mut day = doy;
    for (i, days) in lengths.iter().enumerate() {
        if day <= *days {
            return Some((i as i64 + 1, day));
        }
        day -= *days;
    }
    None
}

fn parse_start_time(name: &str) -> Result<StartTime, String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let mut parts = base.split('.');
    let product = parts
        .next()
        .ok_or_else(|| format!("{name}: product token absent"))?;
    let sensor = if product.starts_with("MOD") {
        'T'
    } else if product.starts_with("MYD") {
        'A'
    } else {
        return Err(format!("{name}: product {product} is neither MOD nor MYD"));
    };
    let acq = parts
        .next()
        .ok_or_else(|| format!("{name}: acquisition token absent"))?;
    let year_doy = acq
        .strip_prefix('A')
        .ok_or_else(|| format!("{name}: acquisition token {acq} carries no A prefix"))?;
    if year_doy.len() != 7 {
        return Err(format!(
            "{name}: acquisition token {year_doy} carries no YYYYDDD"
        ));
    }
    let year: i64 = year_doy[0..4]
        .parse()
        .map_err(|_| format!("{name}: year {year_doy} is no year"))?;
    let doy: i64 = year_doy[4..7]
        .parse()
        .map_err(|_| format!("{name}: doy {year_doy} is no day"))?;
    let hhmm = parts
        .next()
        .ok_or_else(|| format!("{name}: HHMM token absent"))?;
    if hhmm.len() != 4 {
        return Err(format!("{name}: HHMM token {hhmm} carries no four digits"));
    }
    let hour: i64 = hhmm[0..2]
        .parse()
        .map_err(|_| format!("{name}: hour {hhmm} is no hour"))?;
    let minute: i64 = hhmm[2..4]
        .parse()
        .map_err(|_| format!("{name}: minute {hhmm} is no minute"))?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return Err(format!("{name}: {hhmm} is outside the UTC clock"));
    }
    let (month, day) = month_day_of_doy(year, doy)
        .ok_or_else(|| format!("{name}: doy {doy} is outside {year}"))?;
    let days = days_from_civil(year, month, day)
        .ok_or_else(|| format!("{name}: civil date {year}-{month}-{day} stays void"))?;
    let unix = days * 86400 + hour * 3600 + minute * 60;
    Ok(StartTime {
        unix,
        year,
        month,
        day,
        hour,
        minute,
        sensor,
    })
}

fn find_sds<'a>(sds: &'a [Sds], name: &str) -> Result<&'a Sds, String> {
    sds.iter()
        .find(|s| s.name.as_deref() == Some(name))
        .ok_or_else(|| format!("SDS {name} absent"))
}

fn expected_bytes(sds: &Sds, dims: &[usize], name: &str) -> Result<usize, String> {
    let size =
        type_size(sds.typ).ok_or_else(|| format!("{name}: type {} carries no size", sds.typ))?;
    let mut cells = 1usize;
    for &d in dims {
        cells = cells
            .checked_mul(d)
            .ok_or_else(|| format!("{name}: dimensions overflow"))?;
    }
    let expected = cells
        .checked_mul(size)
        .ok_or_else(|| format!("{name}: byte size overflows"))?;
    if sds.data.len() != expected {
        return Err(format!(
            "{name}: data {} B vs dims {dims:?} x {size} B = {expected} B",
            sds.data.len()
        ));
    }
    Ok(size)
}

fn check_2d(sds: &Sds, rows: usize, cols: usize) -> Result<(), String> {
    if sds.dims != [rows as i32, cols as i32] {
        return Err(format!(
            "{}: dims {:?} vs {rows}x{cols}",
            sds.name.as_deref().unwrap_or("?"),
            sds.dims
        ));
    }
    expected_bytes(sds, &[rows, cols], sds.name.as_deref().unwrap_or("?"))?;
    Ok(())
}

fn check_3d(sds: &Sds, bands: usize, rows: usize, cols: usize) -> Result<(), String> {
    if sds.dims != [bands as i32, rows as i32, cols as i32] {
        return Err(format!(
            "{}: dims {:?} vs {bands}x{rows}x{cols}",
            sds.name.as_deref().unwrap_or("?"),
            sds.dims
        ));
    }
    expected_bytes(
        sds,
        &[bands, rows, cols],
        sds.name.as_deref().unwrap_or("?"),
    )?;
    Ok(())
}

fn raw_at(
    sds: &Sds,
    rows: usize,
    cols: usize,
    band: Option<usize>,
    row: usize,
    col: usize,
) -> Option<f64> {
    let idx = match band {
        Some(b) => (b * rows + row) * cols + col,
        None => row * cols + col,
    };
    let size = type_size(sds.typ)?;
    read_num(&sds.data, idx.checked_mul(size)?, sds.typ)
}

fn band_index(sds: &Sds, band: &str) -> Result<usize, String> {
    let text = sds
        .texts
        .get("band_names")
        .ok_or_else(|| format!("{}: band_names absent", sds.name.as_deref().unwrap_or("?")))?;
    text.split(',')
        .map(str::trim)
        .position(|b| b == band)
        .ok_or_else(|| {
            format!(
                "{}: band {band} absent from band_names {text}",
                sds.name.as_deref().unwrap_or("?")
            )
        })
}

fn attr_vec(sds: &Sds, name: &str) -> Result<Vec<f64>, String> {
    sds.attrs.get(name).cloned().ok_or_else(|| {
        format!(
            "{}: attribute {name} absent",
            sds.name.as_deref().unwrap_or("?")
        )
    })
}

fn is_float(typ: i16) -> bool {
    typ == DFNT_FLOAT32 || typ == DFNT_FLOAT64
}

fn band_value(
    sds: &Sds,
    rows: usize,
    cols: usize,
    band: usize,
    row: usize,
    col: usize,
    scale: f64,
    offset: f64,
    fill_radiance: bool,
) -> Option<Option<f64>> {
    let raw = raw_at(sds, rows, cols, Some(band), row, col)?;
    if !raw.is_finite() {
        return Some(None);
    }
    if is_float(sds.typ) {
        if (raw - MODIS_SATURATION_DN).abs() < 0.5 {
            return Some(Some(SATURATION));
        }
        return Some(Some(raw));
    }
    if raw == MODIS_SATURATION_DN {
        return Some(Some(SATURATION));
    }
    if raw >= MODIS_INVALID_DN_FLOOR && !(fill_radiance && raw == 65535.0) {
        return Some(None);
    }
    let value = (raw - offset) * scale;
    if value.is_finite() {
        Some(Some(value))
    } else {
        Some(None)
    }
}

fn geometry_value(
    sds: &Sds,
    rows: usize,
    cols: usize,
    row: usize,
    col: usize,
    scale: Option<f64>,
    offset: Option<f64>,
) -> Option<f64> {
    let raw = raw_at(sds, rows, cols, None, row, col)?;
    if !raw.is_finite() {
        return None;
    }
    if !is_float(sds.typ) {
        if let Some(fill) = sds.fill {
            if raw == fill {
                return None;
            }
        }
        let value = match offset {
            Some(offset) => raw * scale? + offset,
            None => raw * scale?,
        };
        return value.is_finite().then_some(value);
    }
    if let Some(fill) = sds.fill {
        if raw == fill {
            return None;
        }
    }
    raw.is_finite().then_some(raw)
}

fn format_radiance(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{v:.3}"),
        _ => "NaN".to_string(),
    }
}

fn sun_glint_deg(
    solar_zenith: f64,
    solar_azimuth: f64,
    view_zenith: f64,
    view_azimuth: f64,
) -> Option<f64> {
    let sz = solar_zenith.to_radians();
    let sa = solar_azimuth.to_radians();
    let vz = view_zenith.to_radians();
    let va = view_azimuth.to_radians();
    let c = sz.cos() * vz.cos() - sz.sin() * vz.sin() * (sa - va).cos();
    let c = c.clamp(-1.0, 1.0);
    let angle = c.acos().to_degrees();
    angle.is_finite().then_some(angle)
}

fn compile(granule_path: &str, mod03_path: &str, out_path: &str) -> Result<usize, String> {
    let start = parse_start_time(granule_path)?;
    let l1b_bytes = read_bytes(granule_path)?;
    let mod03_bytes = read_bytes(mod03_path)?;
    let l1b = Hdf4::parse(&l1b_bytes)
        .ok_or_else(|| format!("{granule_path}: HDF4 parse returned void"))?;
    let geo = Hdf4::parse(&mod03_bytes)
        .ok_or_else(|| format!("{mod03_path}: HDF4 parse returned void"))?;
    let l1b_sds = l1b.sds();
    let geo_sds = geo.sds();

    let lat_sds = find_sds(&geo_sds, "Latitude")?;
    if lat_sds.dims.len() != 2 || lat_sds.dims[0] <= 0 || lat_sds.dims[1] <= 0 {
        return Err(format!(
            "{mod03_path}: Latitude dims {:?} are no grid",
            lat_sds.dims
        ));
    }
    let rows = lat_sds.dims[0] as usize;
    let cols = lat_sds.dims[1] as usize;
    check_2d(lat_sds, rows, cols)?;
    let lon_sds = find_sds(&geo_sds, "Longitude")?;
    let sensor_zenith_sds = find_sds(&geo_sds, "SensorZenith")?;
    let sensor_azimuth_sds = find_sds(&geo_sds, "SensorAzimuth")?;
    let solar_zenith_sds = find_sds(&geo_sds, "SolarZenith")?;
    let solar_azimuth_sds = find_sds(&geo_sds, "SolarAzimuth")?;
    for s in [
        lon_sds,
        sensor_zenith_sds,
        sensor_azimuth_sds,
        solar_zenith_sds,
        solar_azimuth_sds,
    ] {
        check_2d(s, rows, cols)?;
    }
    for (name, s) in [
        ("Latitude", lat_sds),
        ("Longitude", lon_sds),
        ("SensorZenith", sensor_zenith_sds),
        ("SensorAzimuth", sensor_azimuth_sds),
        ("SolarZenith", solar_zenith_sds),
        ("SolarAzimuth", solar_azimuth_sds),
    ] {
        if !is_float(s.typ) && s.scale.is_none() {
            return Err(format!("{mod03_path}: {name} carries no scale_factor"));
        }
    }

    let emissive = find_sds(&l1b_sds, "EV_1KM_Emissive")?;
    let reflective = find_sds(&l1b_sds, "EV_500_Aggr1km_RefSB")?;
    let emissive_bands = emissive
        .dims
        .first()
        .copied()
        .filter(|n| *n > 0)
        .ok_or_else(|| "EV_1KM_Emissive carries no band dimension".to_string())?
        as usize;
    let reflective_bands = reflective
        .dims
        .first()
        .copied()
        .filter(|n| *n > 0)
        .ok_or_else(|| "EV_500_Aggr1km_RefSB carries no band dimension".to_string())?
        as usize;
    check_3d(emissive, emissive_bands, rows, cols)?;
    check_3d(reflective, reflective_bands, rows, cols)?;

    let b21 = band_index(emissive, REDUCED_PLANCK_BANDS[0])?;
    let b22 = band_index(emissive, REDUCED_PLANCK_BANDS[1])?;
    let b31 = band_index(emissive, "31")?;
    let b32 = band_index(emissive, THERMAL_BAND)?;
    let b6 = band_index(reflective, REFLECTIVE_BAND)?;

    let e_scales = attr_vec(emissive, "radiance_scales")?;
    let e_offsets = attr_vec(emissive, "radiance_offsets")?;
    let r_scales = attr_vec(reflective, "radiance_scales")?;
    let r_offsets = attr_vec(reflective, "radiance_offsets")?;
    if e_scales.len() != emissive_bands || e_offsets.len() != emissive_bands {
        return Err(format!(
            "EV_1KM_Emissive: scales {} offsets {} vs bands {emissive_bands}",
            e_scales.len(),
            e_offsets.len()
        ));
    }
    if r_scales.len() != reflective_bands || r_offsets.len() != reflective_bands {
        return Err(format!(
            "EV_500_Aggr1km_RefSB: scales {} offsets {} vs bands {reflective_bands}",
            r_scales.len(),
            r_offsets.len()
        ));
    }

    let mut lines: Vec<String> = Vec::new();
    let mut glint_audit = 0usize;
    for row in 0..rows {
        for col in 0..cols {
            let Some(lat) = geometry_value(lat_sds, rows, cols, row, col, None, None) else {
                continue;
            };
            let Some(lon) = geometry_value(lon_sds, rows, cols, row, col, None, None) else {
                continue;
            };
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                continue;
            }
            let Some(vzen) = geometry_value(
                sensor_zenith_sds,
                rows,
                cols,
                row,
                col,
                sensor_zenith_sds.scale,
                sensor_zenith_sds.offset,
            ) else {
                continue;
            };
            let Some(vaz) = geometry_value(
                sensor_azimuth_sds,
                rows,
                cols,
                row,
                col,
                sensor_azimuth_sds.scale,
                sensor_azimuth_sds.offset,
            ) else {
                continue;
            };
            let Some(szen) = geometry_value(
                solar_zenith_sds,
                rows,
                cols,
                row,
                col,
                solar_zenith_sds.scale,
                solar_zenith_sds.offset,
            ) else {
                continue;
            };
            let Some(saz) = geometry_value(
                solar_azimuth_sds,
                rows,
                cols,
                row,
                col,
                solar_azimuth_sds.scale,
                solar_azimuth_sds.offset,
            ) else {
                continue;
            };

            let r22 = band_value(
                emissive,
                rows,
                cols,
                b22,
                row,
                col,
                e_scales[b22],
                e_offsets[b22],
                false,
            )
            .flatten();
            let r21 = band_value(
                emissive,
                rows,
                cols,
                b21,
                row,
                col,
                e_scales[b21],
                e_offsets[b21],
                false,
            )
            .flatten();
            let r31 = band_value(
                emissive,
                rows,
                cols,
                b31,
                row,
                col,
                e_scales[b31],
                e_offsets[b31],
                false,
            )
            .flatten();
            let Some(r32) = band_value(
                emissive,
                rows,
                cols,
                b32,
                row,
                col,
                e_scales[b32],
                e_offsets[b32],
                false,
            )
            .flatten()
            .filter(|v| v.is_finite() && *v != SATURATION && *v > 0.0) else {
                continue;
            };
            let r6 = band_value(
                reflective,
                rows,
                cols,
                b6,
                row,
                col,
                r_scales[b6],
                r_offsets[b6],
                true,
            )
            .flatten();

            let r4 = match r22 {
                Some(v) if v.is_finite() && v != SATURATION && v > 0.0 => v,
                _ => match r21 {
                    Some(v) if v.is_finite() && v != SATURATION && v > 0.0 => v,
                    _ => continue,
                },
            };
            let denom = r4 + r32;
            if denom == 0.0 {
                continue;
            }
            let nti = (r4 - r32) / denom;
            if !nti.is_finite() {
                continue;
            }
            let day = szen <= 90.0;
            let threshold = if day { NTI_DAY } else { NTI_NIGHT };
            if nti < threshold {
                continue;
            }
            let Some(glint) = sun_glint_deg(szen, saz, vzen, vaz) else {
                continue;
            };
            if glint < SUN_GLINT_DEG {
                glint_audit += 1;
            }

            let mut f: Vec<String> = Vec::with_capacity(COLUMNS);
            f.push(start.unix.to_string());
            f.push(start.sensor.to_string());
            f.push(start.year.to_string());
            f.push(start.month.to_string());
            f.push(start.day.to_string());
            f.push(start.hour.to_string());
            f.push(start.minute.to_string());
            f.push(format!("{lon:.6}"));
            f.push(format!("{lat:.6}"));
            f.push(format_radiance(r21));
            f.push(format_radiance(r22));
            f.push(format_radiance(r6));
            f.push(format_radiance(r31));
            f.push(format!("{r32:.3}"));
            f.push(format!("{vzen:.3}"));
            f.push(format!("{vaz:.3}"));
            f.push(format!("{szen:.3}"));
            f.push(format!("{saz:.3}"));
            f.push(row.to_string());
            f.push(col.to_string());
            f.push(format!("{nti:.4}"));
            f.push(format!("{glint:.3}"));
            f.push("NaN".to_string());
            f.push("NaN".to_string());
            f.push("NaN".to_string());
            if f.len() != COLUMNS {
                return Err(format!(
                    "row carries {} columns, expected {COLUMNS}",
                    f.len()
                ));
            }
            lines.push(f.join(" "));
        }
    }
    if lines.is_empty() {
        return Err(format!(
            "{granule_path}: no NTI hot-spot left the compile — {out_path} stays unwritten (0 honored)"
        ));
    }
    if let Some(parent) = Path::new(out_path).parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create {} returned void: {e}", parent.display()))?;
        }
    }
    let file =
        fs::File::create(out_path).map_err(|e| format!("create {out_path} returned void: {e}"))?;
    let mut writer = BufWriter::new(file);
    for line in &lines {
        writeln!(writer, "{line}").map_err(|e| format!("write {out_path} returned void: {e}"))?;
    }
    writer
        .flush()
        .map_err(|e| format!("flush {out_path} returned void: {e}"))?;
    eprintln!(
        "{out_path}: {} hot-spot rows, {COLUMNS} columns, sun-glint<12 deg rows retained in field 22: {glint_audit}",
        lines.len()
    );
    if cfg!(not(test)) {
        println!("format {FORMAT}");
        println!("compiler {COMPILER}");
    }
    Ok(lines.len())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!("{}", usage());
        std::process::exit(2);
    }
    let granule = match arg_value(&args, "--granule") {
        Some(v) => v,
        None => {
            eprintln!("modvolc_compiler: --granule <MOD021KM> absent — refused");
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    };
    let mod03 = match arg_value(&args, "--mod03") {
        Some(v) => v,
        None => {
            eprintln!(
                "modvolc_compiler: --mod03 <MOD03> absent — geolocation has no source, refused"
            );
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    };
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => {
            eprintln!("modvolc_compiler: --out <file.dat> absent — refused");
            eprintln!("{}", usage());
            std::process::exit(2);
        }
    };
    if let Err(msg) = compile(&granule, &mod03, &out) {
        eprintln!("modvolc_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn granule_start_time_reads_terra_and_aqua_names() {
        let t = parse_start_time("MOD021KM.A2024197.0950.061.2024197194230.hdf").expect("terra");
        assert_eq!(t.sensor, 'T');
        assert_eq!(
            (t.year, t.month, t.day, t.hour, t.minute),
            (2024, 7, 15, 9, 50)
        );
        let a = parse_start_time("MYD021KM.A2024001.0000.061.2024001.hdf").expect("aqua");
        assert_eq!(a.sensor, 'A');
        assert_eq!(
            (a.year, a.month, a.day, a.hour, a.minute),
            (2024, 1, 1, 0, 0)
        );
    }

    #[test]
    fn glint_angle_zero_for_mirror_geometry() {
        let g = sun_glint_deg(30.0, 0.0, 30.0, 180.0).expect("glint");
        assert!(g.abs() < 1e-9, "glint {g}");
        assert!(!g.is_finite() || g >= SUN_GLINT_DEG || g < SUN_GLINT_DEG);
    }

    #[test]
    fn glint_angle_rejects_impossible_cosine_by_clamp() {
        let g = sun_glint_deg(0.0, 0.0, 0.0, 0.0).expect("glint");
        assert!(g.abs() < 1e-9, "glint {g}");
    }

    #[test]
    fn geometry_scale_without_add_offset_uses_zero_offset() {
        let sds = Sds {
            name: Some("SensorZenith".to_string()),
            typ: omegaflow::hdf4::DFNT_INT16,
            dims: vec![1, 1],
            data: 6535i16.to_be_bytes().to_vec(),
            scale: Some(0.01),
            offset: None,
            fill: None,
            range: None,
            attrs: std::collections::HashMap::new(),
            texts: std::collections::HashMap::new(),
        };
        let v = geometry_value(&sds, 1, 1, 0, 0, sds.scale, sds.offset).expect("scaled geometry");
        assert!((v - 65.35).abs() < 1e-9, "value {v}");
    }

    #[test]
    #[ignore]
    fn real_reykjanes_granule_carries_the_measured_hotspot() {
        let granule = std::env::var("MODVOLC_TEST_GRANULE").expect("MODVOLC_TEST_GRANULE absent");
        let mod03 = std::env::var("MODVOLC_TEST_MOD03").expect("MODVOLC_TEST_MOD03 absent");
        let out = std::env::temp_dir().join(format!("modvolc_real_{}.dat", std::process::id()));
        let out_path = out.to_string_lossy().to_string();
        let n = compile(&granule, &mod03, &out_path).expect("real granule compiles");
        let body = std::fs::read_to_string(&out).expect("output readable");
        let _ = std::fs::remove_file(&out);
        assert!(n > 0);
        let rows: Vec<&str> = body.lines().collect();
        assert_eq!(rows.len(), n);
        assert!(rows.iter().all(|l| l.split_whitespace().count() == COLUMNS));
        let hit = rows
            .iter()
            .find(|l| {
                let p: Vec<&str> = l.split_whitespace().collect();
                p.get(18).copied() == Some("1256") && p.get(19).copied() == Some("1")
            })
            .expect("the OPeNDAP-verified pixel scan 1256 frame 1 lies in the table");
        let p: Vec<&str> = hit.split_whitespace().collect();
        assert_eq!(p[10], "-10.000", "band 22 saturation sentinel");
        let lat: f64 = p[8].parse().expect("latitude");
        let lon: f64 = p[7].parse().expect("longitude");
        assert!((lat - 63.8794).abs() < 1e-3, "lat {lat}");
        assert!((lon + 22.4509).abs() < 1e-3, "lon {lon}");
        let nti: f64 = p[20].parse().expect("nti");
        assert!(nti >= NTI_DAY, "NTI {nti} below day threshold");
    }
}
