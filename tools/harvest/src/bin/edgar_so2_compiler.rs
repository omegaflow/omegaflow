use omegaflow::archivar::embedded_lsk;
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::geo::{GeoRec, REC_BYTES, parse_bin, write_bin};
use omegaflow::archivar::hdf5::{Endian, Hdf5Attribute, Hdf5File, Hdf5Note};
use omegaflow::archivar::inflate::zip_members;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::archivar::units::cf_time_unix_seconds;
use omegaflow::cdn::keep_local;
use omegaflow::lsk::days_from_civil;

const NETLOC: &str = "jeodpp.jrc.ec.europa.eu";
const URL: &str = "https://jeodpp.jrc.ec.europa.eu/ftp/jrc-opendata/EDGAR/datasets/v81_FT2022_AP_new/SO2/TOTALS/flx_nc/v8.1_FT2022_AP_SO2_2022_TOTALS_flx_nc.zip";
const FORMAT: &str = "edgar_v81_so2_emission";
const COMPILER: &str = "tools/harvest/src/bin/edgar_so2_compiler.rs";
const DEFAULT_OUT: &str = "edgar_v81_so2_emission.bin";
const MAGIC: [u8; 4] = *b"EDG1";
const COMP_SO2: u32 = 1;
const DEFAULT_STRIDE: usize = 1;
const SECS_PER_DAY: f64 = 86400.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn parse_step(args: &[String], name: &str, default: usize) -> Result<usize, String> {
    match arg_value(args, name) {
        Some(v) => {
            let n = v
                .parse::<usize>()
                .map_err(|_| format!("{name} {v} carries no positive step"))?;
            if n == 0 {
                return Err(format!("{name} carries no positive step"));
            }
            Ok(n)
        }
        None => Ok(default),
    }
}

fn attr_text(a: &Hdf5Attribute) -> Option<String> {
    if a.datatype.class != 3 {
        return None;
    }
    Some(
        String::from_utf8_lossy(&a.data)
            .trim_end_matches('\0')
            .trim()
            .to_string(),
    )
}

fn attr_f64(a: &Hdf5Attribute) -> Option<f64> {
    let be = a.datatype.endian == Endian::Be;
    match a.datatype.class {
        1 => match a.datatype.size {
            4 if a.data.len() >= 4 => {
                let b: [u8; 4] = a.data[0..4].try_into().ok()?;
                Some(if be {
                    f32::from_be_bytes(b) as f64
                } else {
                    f32::from_le_bytes(b) as f64
                })
            }
            8 if a.data.len() >= 8 => {
                let b: [u8; 8] = a.data[0..8].try_into().ok()?;
                Some(if be {
                    f64::from_be_bytes(b)
                } else {
                    f64::from_le_bytes(b)
                })
            }
            _ => None,
        },
        0 => match a.datatype.size {
            1 if !a.data.is_empty() => Some(if a.datatype.signed {
                a.data[0] as i8 as f64
            } else {
                a.data[0] as f64
            }),
            2 if a.data.len() >= 2 => {
                let b: [u8; 2] = a.data[0..2].try_into().ok()?;
                Some(if a.datatype.signed {
                    (if be {
                        i16::from_be_bytes(b)
                    } else {
                        i16::from_le_bytes(b)
                    }) as f64
                } else {
                    (if be {
                        u16::from_be_bytes(b)
                    } else {
                        u16::from_le_bytes(b)
                    }) as f64
                })
            }
            4 if a.data.len() >= 4 => {
                let b: [u8; 4] = a.data[0..4].try_into().ok()?;
                Some(if a.datatype.signed {
                    (if be {
                        i32::from_be_bytes(b)
                    } else {
                        i32::from_le_bytes(b)
                    }) as f64
                } else {
                    (if be {
                        u32::from_be_bytes(b)
                    } else {
                        u32::from_le_bytes(b)
                    }) as f64
                })
            }
            8 if a.data.len() >= 8 => {
                let b: [u8; 8] = a.data[0..8].try_into().ok()?;
                Some(if a.datatype.signed {
                    (if be {
                        i64::from_be_bytes(b)
                    } else {
                        i64::from_le_bytes(b)
                    }) as f64
                } else {
                    (if be {
                        u64::from_be_bytes(b)
                    } else {
                        u64::from_le_bytes(b)
                    }) as f64
                })
            }
            _ => None,
        },
        _ => None,
    }
}

fn file_attr_text(file: &Hdf5File, path: &str, key: &str) -> Option<String> {
    attr_text(file.attribute(path, key)?)
}

fn file_attr_f64(file: &Hdf5File, path: &str, key: &str) -> Option<f64> {
    attr_f64(file.attribute(path, key)?)
}

fn note_text(note: &Hdf5Note) -> String {
    format!("{note:?}")
}

fn member_from_zip(bytes: &[u8]) -> Result<(String, Vec<u8>), String> {
    let mut found: Option<(String, Vec<u8>)> = None;
    let seen = zip_members(bytes, |name, data| {
        if found.is_none() && name.to_ascii_lowercase().ends_with(".nc") {
            found = Some((name.to_string(), data.to_vec()));
        }
    })
    .ok_or_else(|| "the archive carries no readable zip directory".to_string())?;
    if seen == 0 {
        return Err("the zip directory carries no member".to_string());
    }
    found.ok_or_else(|| "the archive carries no .nc member".to_string())
}

fn load_source(args: &[String]) -> Result<(String, Vec<u8>, Option<String>), String> {
    let (src, bytes) = if let Some(path) = arg_value(args, "--file") {
        let bytes = std::fs::read(&path).map_err(|e| format!("read {path} returned void: {e}"))?;
        (path, bytes)
    } else if let Some(path) = arg_value(args, "--nc") {
        let bytes = std::fs::read(&path).map_err(|e| format!("read {path} returned void: {e}"))?;
        (path, bytes)
    } else {
        let url = match arg_value(args, "--url") {
            Some(value) => value,
            None => URL.to_string(),
        };
        let bytes = fetch_raw_bytes(&url).ok_or_else(|| format!("{url}: fetch void"))?;
        (url, bytes)
    };
    if bytes.starts_with(&[0x89, b'H', b'D', b'F', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Ok((src, bytes, None));
    }
    if bytes.starts_with(b"PK\x03\x04") {
        let (name, nc) = member_from_zip(&bytes)?;
        return Ok((src, nc, Some(name)));
    }
    Err(format!(
        "{src}: {} B carry neither the HDF5 signature nor a zip member (0 honored)",
        bytes.len()
    ))
}

struct Axis {
    values: Vec<f64>,
}

fn axis_var(file: &Hdf5File, pred: &dyn Fn(&str, Option<&str>) -> bool) -> Option<String> {
    let root = file.root().ok()?;
    for link in &root.links {
        if link.addr == u64::MAX {
            continue;
        }
        let Ok(obj) = file.resolve(&link.name) else {
            continue;
        };
        if obj.dataspace.as_ref().is_some_and(|d| d.dims.len() == 1)
            && pred(
                &link.name,
                file_attr_text(file, &link.name, "standard_name").as_deref(),
            )
        {
            return Some(link.name.clone());
        }
    }
    None
}

fn read_axis(file: &Hdf5File, name: &str) -> Result<Axis, String> {
    let (_, ds, dt) = file
        .dataset(name)
        .map_err(|e| format!("{name}: dataset absent ({})", note_text(&e)))?;
    if ds.dims.len() != 1 {
        return Err(format!("{name}: rank {} is not one", ds.dims.len()));
    }
    let values = if dt.class == 1 && dt.size == 4 {
        file.read_f32_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
            .into_iter()
            .map(|v| v as f64)
            .collect()
    } else {
        file.read_f64_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
    };
    Ok(Axis { values })
}

struct FluxVar {
    units: String,
    values: Vec<f64>,
}

fn find_flux_var(file: &Hdf5File, nlat: usize, nlon: usize) -> Result<(String, Vec<u64>), String> {
    for name in ["fluxes", "emissions", "emission"] {
        if let Ok((_, ds, _)) = file.dataset(name) {
            if ds.dims.len() == 2 || ds.dims.len() == 3 {
                return Ok((name.to_string(), ds.dims.clone()));
            }
        }
    }
    let root = file
        .root()
        .map_err(|e| format!("root absent ({})", note_text(&e)))?;
    for link in &root.links {
        if link.addr == u64::MAX {
            continue;
        }
        let Ok((_, ds, _)) = file.dataset(&link.name) else {
            continue;
        };
        if ds.dims.len() == 2 && ds.dims[0] as usize == nlat && ds.dims[1] as usize == nlon {
            return Ok((link.name.clone(), ds.dims.clone()));
        }
    }
    Err(format!(
        "no flux dataset with shape [nlat={nlat}, nlon={nlon}] or [nt, nlat, nlon] in the header"
    ))
}

fn read_flux_var(file: &Hdf5File, name: &str, dims: &[u64]) -> Result<FluxVar, String> {
    let (_, _, dt) = file
        .dataset(name)
        .map_err(|e| format!("{name}: dataset absent ({})", note_text(&e)))?;
    let units = match file_attr_text(file, name, "units") {
        Some(value) => value,
        None => String::new(),
    };
    if !(units.contains("kg") && units.contains("m-2") && units.contains("s-1"))
        && !(units.contains("kg") && units.contains("m2") && units.contains("s"))
    {
        return Err(format!(
            "{name}: units '{units}' are not the SO2 emission flux kg m-2 s-1"
        ));
    }
    let values = if dt.class == 1 && dt.size == 4 {
        file.read_f32_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
            .into_iter()
            .map(|v| v as f64)
            .collect()
    } else if dt.class == 1 && dt.size == 8 {
        file.read_f64_dataset(name)
            .map_err(|e| format!("{name}: values unread ({})", note_text(&e)))?
    } else {
        return Err(format!(
            "{name}: datatype class {} size {} is not float",
            dt.class, dt.size
        ));
    };
    let expected: usize = dims.iter().fold(1usize, |a, d| a * (*d as usize));
    if values.len() != expected {
        return Err(format!(
            "{name}: {} values against {expected} cells",
            values.len()
        ));
    }
    Ok(FluxVar { units, values })
}

fn unix_to_tdb(unix: f64) -> Result<f64, String> {
    let lsk = embedded_lsk().ok_or_else(|| {
        "the embedded naif0012.tls stays unread — the epoch stays untranslated".to_string()
    })?;
    lsk.unix_to_tdb(unix)
        .ok_or_else(|| format!("Unix {unix} stays untranslated to TDB"))
}

fn time_axis(file: &Hdf5File, nt: usize) -> Result<Vec<f64>, String> {
    let Some(name) = axis_var(file, &|n, _| n.eq_ignore_ascii_case("time")) else {
        return Err("rank-3 flux dataset carries no time coordinate".to_string());
    };
    let units =
        file_attr_text(file, &name, "units").ok_or_else(|| format!("{name}: units absent"))?;
    let raw = read_axis(file, &name)?.values;
    if raw.len() != nt {
        return Err(format!("{name}: {} values against nt={nt}", raw.len()));
    }
    let mut out = Vec::with_capacity(nt);
    for v in raw {
        let unix = cf_time_unix_seconds(&units, v)
            .ok_or_else(|| format!("{name}: time '{units}' value {v} stays unread"))?;
        out.push(unix_to_tdb(unix)?);
    }
    Ok(out)
}

fn year_unix(year: f64) -> Result<f64, String> {
    if !year.is_finite() || year.fract() != 0.0 || !(1800.0..=2200.0).contains(&year) {
        return Err(format!("year {year} is not a calendar year"));
    }
    let days = days_from_civil(year as i64, 1, 1)
        .ok_or_else(|| format!("year {year} stays uncompiled"))?;
    Ok(days as f64 * SECS_PER_DAY)
}

fn fixed_year_time(file: &Hdf5File, var: &str) -> Result<f64, String> {
    let year = file_attr_f64(file, var, "year")
        .or_else(|| file_attr_f64(file, "", "year"))
        .or_else(|| {
            file_attr_text(file, var, "year")
                .or_else(|| file_attr_text(file, "", "year"))
                .and_then(|s| s.trim().parse::<f64>().ok())
        })
        .ok_or_else(|| format!("{var}: no time coordinate and no numeric 'year' attribute"))?;
    unix_to_tdb(year_unix(year)?)
}

fn inspect(file: &Hdf5File) {
    let Ok(root) = file.root() else {
        eprintln!("root absent");
        return;
    };
    for a in &root.attrs {
        if let Some(t) = attr_text(a) {
            println!("root attr {} = {}", a.name, t);
        } else if let Some(v) = attr_f64(a) {
            println!("root attr {} = {}", a.name, v);
        }
    }
    for link in &root.links {
        let Ok(obj) = file.resolve(&link.name) else {
            continue;
        };
        if let Some(ds) = &obj.dataspace {
            let dims: Vec<String> = ds.dims.iter().map(|d| d.to_string()).collect();
            let (class, size) = match obj.datatype.as_ref() {
                Some(d) => (d.class, d.size),
                None => (u8::MAX, 0),
            };
            let layout = match &obj.layout {
                Some(omegaflow::archivar::hdf5::Hdf5Layout::Contiguous { addr, size }) => {
                    format!("contiguous@{addr}+{size}")
                }
                Some(omegaflow::archivar::hdf5::Hdf5Layout::Chunked { chunk_dims, .. }) => {
                    format!("chunked{chunk_dims:?}")
                }
                Some(omegaflow::archivar::hdf5::Hdf5Layout::Compact { data }) => {
                    format!("compact({} B)", data.len())
                }
                None => "absent".to_string(),
            };
            println!(
                "dataset {} class {} size {} dims [{}] layout {}",
                link.name,
                class,
                size,
                dims.join(","),
                layout
            );
            for a in &obj.attrs {
                if let Some(t) = attr_text(a) {
                    println!("  attr {} = {}", a.name, t);
                } else if let Some(v) = attr_f64(a) {
                    println!("  attr {} = {}", a.name, v);
                }
            }
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = has_flag(args, "--ci-mode");
    let inspect_mode = has_flag(args, "--inspect");
    let stat_mode = has_flag(args, "--stat");
    let stride = parse_step(args, "--stride", DEFAULT_STRIDE)?;
    let limit = parse_step(args, "--limit", usize::MAX)?;
    let (src, zip_or_nc, member) = load_source(args)?;
    let file = Hdf5File::parse(&zip_or_nc)
        .map_err(|e| format!("{src}: HDF5 parse void ({})", note_text(&e)))?;
    if inspect_mode {
        if let Some(m) = &member {
            eprintln!("{src}: member {m}");
        }
        inspect(&file);
        return Ok(());
    }

    let lat_name = axis_var(&file, &|n, std| {
        n.eq_ignore_ascii_case("lat")
            || n.eq_ignore_ascii_case("latitude")
            || std == Some("latitude")
    })
    .ok_or_else(|| format!("{src}: no latitude coordinate axis in the header"))?;
    let lon_name = axis_var(&file, &|n, std| {
        n.eq_ignore_ascii_case("lon")
            || n.eq_ignore_ascii_case("longitude")
            || std == Some("longitude")
    })
    .ok_or_else(|| format!("{src}: no longitude coordinate axis in the header"))?;
    let lat = read_axis(&file, &lat_name)?;
    let lon = read_axis(&file, &lon_name)?;

    let (var_name, dims) = find_flux_var(&file, lat.values.len(), lon.values.len())?;
    let (nt, nlat, nlon) = match dims.as_slice() {
        [a, b] => {
            if *a as usize != lat.values.len() || *b as usize != lon.values.len() {
                return Err(format!(
                    "{var_name}: dims [{a},{b}] do not match lat {} lon {}",
                    lat.values.len(),
                    lon.values.len()
                ));
            }
            (1usize, *a as usize, *b as usize)
        }
        [t, a, b] => {
            if *a as usize != lat.values.len() || *b as usize != lon.values.len() {
                return Err(format!(
                    "{var_name}: dims [{t},{a},{b}] are not [time, lat={}, lon={}]",
                    lat.values.len(),
                    lon.values.len()
                ));
            }
            (*t as usize, *a as usize, *b as usize)
        }
        _ => {
            return Err(format!(
                "{var_name}: rank {} is neither 2 nor 3",
                dims.len()
            ));
        }
    };
    let times = if dims.len() == 2 {
        vec![fixed_year_time(&file, &var_name)?]
    } else {
        time_axis(&file, nt)?
    };
    let flux = read_flux_var(&file, &var_name, &dims)?;
    let fill = file_attr_f64(&file, &var_name, "_FillValue")
        .or_else(|| file_attr_f64(&file, &var_name, "missing_value"));

    let mut finite_total = 0usize;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0f64;
    for &v in &flux.values {
        if !v.is_finite() || fill.is_some_and(|f| v == f) {
            continue;
        }
        finite_total += 1;
        min = min.min(v);
        max = max.max(v);
        sum += v;
    }
    if finite_total == 0 {
        return Err(format!(
            "{src}:{var_name}: no finite emission flux cell in {} values — the bin stays unwritten (0 honored)",
            flux.values.len()
        ));
    }

    let mut rows = 0usize;
    let sampled_lat = (nlat + stride - 1) / stride;
    let sampled_lon = (nlon + stride - 1) / stride;
    let sampled_total = nt * sampled_lat * sampled_lon;
    let year_attr = match file_attr_f64(&file, &var_name, "year")
        .or_else(|| file_attr_f64(&file, "", "year"))
        .map(|y| y.to_string())
        .or_else(|| {
            file_attr_text(&file, &var_name, "year").or_else(|| file_attr_text(&file, "", "year"))
        }) {
        Some(value) => value,
        None => "absent".to_string(),
    };
    let global_total = match file_attr_text(&file, &var_name, "global_total")
        .or_else(|| file_attr_text(&file, "", "global_total"))
    {
        Some(value) => value,
        None => "absent".to_string(),
    };
    let description = match file_attr_text(&file, &var_name, "description")
        .or_else(|| file_attr_text(&file, &var_name, "long_name"))
    {
        Some(value) => value,
        None => "TOTALS".to_string(),
    };
    let source_label = match member.as_deref() {
        Some(m) => format!("{src}:{m}"),
        None => src.clone(),
    };

    eprintln!(
        "{source_label}: HDF5 {var_name} [nt={nt}, lat={nlat}, lon={nlon}] unit '{}' dims {dims:?}, finite {finite_total}/{} min {min:e} max {max:e} sum {sum:e}",
        flux.units,
        flux.values.len()
    );
    eprintln!(
        "  attrs: description={description}, year={year_attr}, global_total={global_total}; units {}",
        flux.units
    );
    if dims.len() == 2 {
        eprintln!(
            "  source carries no time coordinate: rank-2 annual total flux, t fixed to {year_attr}-01-01T00:00:00Z (TDB {})",
            times[0]
        );
    }
    if stride > 1 {
        eprintln!(
            "  sampling: every {stride}. cell in lat and lon -> {sampled_lat}x{sampled_lon} = {sampled_total} cells of full {finite_total} finite cells; {nlat}x{nlon} native grid 0.1 deg"
        );
    } else {
        eprintln!(
            "  full grid: every finite cell of the {nlat}x{nlon} native grid is emitted (no spatial sampling, stride 1)"
        );
    }
    if stat_mode {
        eprintln!(
            "stat: {sampled_total} candidate cells at stride {stride}; full GeoRec output would be 8 + {finite_total} * {REC_BYTES} = {} B",
            8usize + finite_total * REC_BYTES
        );
        return Ok(());
    }

    let mut records: Vec<GeoRec> = Vec::new();
    'outer: for ti in 0..nt {
        for li in (0..nlat).step_by(stride) {
            for lj in (0..nlon).step_by(stride) {
                let v = flux.values[ti * nlat * nlon + li * nlon + lj];
                if !v.is_finite() || fill.is_some_and(|f| v == f) {
                    continue;
                }
                let Some((&lat_v, &lon_v)) = lat.values.get(li).zip(lon.values.get(lj)) else {
                    continue;
                };
                if !lat_v.is_finite() || !lon_v.is_finite() {
                    continue;
                }
                records.push(GeoRec {
                    t: times[ti],
                    lat: lat_v,
                    lon: lon_v,
                    alt: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    val: v,
                    comp: COMP_SO2,
                    station: 0,
                });
                rows += 1;
                if rows >= limit {
                    break 'outer;
                }
            }
        }
    }
    if records.is_empty() {
        return Err(format!(
            "{source_label}: no finite emission flux cell left the harvest — the bin stays unwritten (0 honored)"
        ));
    }

    let out = match arg_value(args, "--out") {
        Some(value) => value,
        None => DEFAULT_OUT.to_string(),
    };
    if let Some(parent) = std::path::Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create {} void: {e}", parent.display()))?;
    }
    let bytes = write_bin(MAGIC, &records);
    std::fs::write(&out, &bytes).map_err(|e| format!("write {out} returned void: {e}"))?;
    match parse_bin(MAGIC, &bytes) {
        Some(parsed) if parsed.len() == records.len() => {}
        Some(parsed) => {
            return Err(format!(
                "{out}: {} parsed vs {} written — the asset stays unverified",
                parsed.len(),
                records.len()
            ));
        }
        None => {
            return Err(format!(
                "{out}: roundtrip parse void — the asset stays unverified"
            ));
        }
    }
    let out_name = match std::path::Path::new(&out)
        .file_name()
        .and_then(|n| n.to_str())
    {
        Some(name) => name,
        None => out.as_str(),
    };
    let netloc = match arg_value(args, "--netloc") {
        Some(value) => value,
        None => NETLOC.to_string(),
    };
    eprintln!(
        "{out}: {} GeoRec cells ({nlat}x{nlon} grid, stride {stride}, {} time step(s)), {} B — roundtrip parses",
        records.len(),
        times.len(),
        bytes.len()
    );
    println!("url local/{netloc}/{out_name}");
    println!("origin {src}");
    println!("compiler {COMPILER}");
    println!("format {FORMAT}");
    println!("sha256 {}", sha256_hex(&bytes));
    println!("cells {}", records.len());
    if ci_mode && !keep_local(&netloc, &out) {
        return Err(format!("{out}: CDN upload did not reach the release"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || has_flag(&args, "--help") || has_flag(&args, "-h") {
        eprintln!(
            "usage: edgar_so2_compiler [--file <zip|nc> | --nc <nc> | --url <zip-url>] [--out <path>] [--stride N] [--limit N] [--netloc <netloc>] [--stat] [--inspect] [--ci-mode]"
        );
        eprintln!("  source: {URL}");
        eprintln!(
            "  member: v8.1_FT2022_AP_SO2_2022_TOTALS_flx.nc, variable fluxes [lat=1800, lon=3600]"
        );
        eprintln!("  unit: kg m-2 s-1 (annual total flux, year 2022; no time dimension)");
        eprintln!("  output: GeoRec bin (magic EDG1) with comp 1 = edgar_v81_so2_emission_kg_m2_s");
        return;
    }
    if let Err(msg) = run(&args) {
        eprintln!("edgar_so2_compiler: {msg}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_year_epoch_is_january_first_unix() {
        assert_eq!(year_unix(2022.0), Ok(1_640_995_200.0));
        assert_eq!(
            year_unix(2022.5),
            Err("year 2022.5 is not a calendar year".to_string())
        );
    }
}
