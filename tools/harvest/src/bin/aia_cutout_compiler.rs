use omegaflow::archivar::LeapSeconds;
use omegaflow::archivar::aia_cutout::{
    REC_BYTES, SLOT_BAND, SLOT_EPOCH, SLOT_PRESENCE, SLOT_VAL, SLOT_X, SLOT_Y, band_component,
    parse_bin, write_bin,
};
use omegaflow::archivar::embedded_lsk;
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::fits::{FitsCompressedImage, FitsHeader};
use omegaflow::archivar::json::{JsonVal, jnum, parse_json};
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;
use omegaflow::lsk::days_from_civil;

const CDN_TAG: &str = "jsoc.stanford.edu";
const JSOC_FETCH: &str = "http://jsoc.stanford.edu/cgi-bin/ajax/jsoc_fetch";
const JSOC_INFO: &str = "http://jsoc.stanford.edu/cgi-bin/ajax/jsoc_info";
const JSOC_DL: &str = "https://jsoc1.stanford.edu";
const REQUESTOR: &str = "code@omegaflow.space";
const MAX_SIDE_PX: u32 = 512;
const MAX_PIXELS: u64 = 65536;
const RECORD_TOLERANCE_S: f64 = 6.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_u32(args: &[String], name: &str) -> Result<u32, String> {
    let raw = arg_value(args, name).ok_or_else(|| format!("{name} absent — refused"))?;
    raw.parse::<u32>()
        .map_err(|_| format!("{name} {raw} carries no u32"))
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn iso_unix(s: &str) -> Option<f64> {
    let t = s.trim();
    let (date, time) = t.split_once('T')?;
    let mut dparts = date.split('-');
    let year: i64 = dparts.next()?.parse().ok()?;
    let month: i64 = dparts.next()?.parse().ok()?;
    let day: i64 = dparts.next()?.parse().ok()?;
    let time = time.strip_suffix('Z').unwrap_or(time);
    let mut tparts = time.split(':');
    let hour: f64 = tparts.next()?.parse().ok()?;
    let minute: f64 = tparts.next()?.parse().ok()?;
    let sec: f64 = tparts.next()?.parse().ok()?;
    let days = days_from_civil(year, month, day)?;
    Some(days as f64 * 86400.0 + hour * 3600.0 + minute * 60.0 + sec)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn jsoc_utc(unix: f64) -> Option<String> {
    let whole = unix.floor();
    let days = (whole / 86400.0).floor() as i64;
    let sod = whole - days as f64 * 86400.0;
    let (y, mo, d) = civil_from_days(days);
    let hh = (sod / 3600.0).floor() as i64;
    let mm = ((sod - hh as f64 * 3600.0) / 60.0).floor() as i64;
    let ss = (sod - hh as f64 * 3600.0 - mm as f64 * 60.0).floor() as i64;
    Some(format!("{y:04}.{mo:02}.{d:02}_{hh:02}:{mm:02}:{ss:02}_UTC"))
}

fn keyword_strings(root: &JsonVal, name: &str) -> Option<Vec<String>> {
    let JsonVal::Obj(map) = root else {
        return None;
    };
    let JsonVal::Arr(keywords) = map.get("keywords")? else {
        return None;
    };
    for kw in keywords {
        let JsonVal::Obj(km) = kw else { continue };
        if let Some(JsonVal::Str(n)) = km.get("name") {
            if n != name {
                continue;
            }
        } else {
            continue;
        }
        let Some(JsonVal::Arr(vals)) = km.get("values") else {
            return None;
        };
        let mut out = Vec::with_capacity(vals.len());
        for v in vals {
            match v {
                JsonVal::Str(s) => out.push(s.clone()),
                _ => out.push(String::new()),
            }
        }
        return Some(out);
    }
    None
}

fn closest_record(time_unix: f64, band: &str) -> Result<(String, f64), String> {
    let start = jsoc_utc(time_unix - 12.0).ok_or("the request time lies outside the calendar")?;
    let ds = format!("aia.lev1[{start}/30s][? WAVELNTH={band} ?]");
    let url = format!(
        "{}?ds={}&op=rs_list&key=T_REC,WAVELNTH",
        JSOC_INFO,
        percent_encode(&ds)
    );
    let body =
        fetch_raw_bytes(&url).ok_or_else(|| format!("{JSOC_INFO}: listing returned void"))?;
    let text = String::from_utf8_lossy(&body);
    let json = parse_json(&text).ok_or_else(|| "jsoc_info carries no JSON".to_string())?;
    let recs = keyword_strings(&json, "T_REC")
        .ok_or_else(|| "jsoc_info carries no T_REC values".to_string())?;
    let mut best: Option<(String, f64, f64)> = None;
    for rec in recs {
        let Some(u) = iso_unix(&rec) else { continue };
        let d = (u - time_unix).abs();
        if best.as_ref().is_none_or(|(_, _, bd)| d < *bd) {
            best = Some((rec, u, d));
        }
    }
    let Some((rec, unix, delta)) = best else {
        return Err(format!("no AIA record near {time_unix}"));
    };
    if delta > RECORD_TOLERANCE_S {
        return Err(format!(
            "nearest AIA record {rec} is {delta:.3} s from the request (bound {RECORD_TOLERANCE_S} s)"
        ));
    }
    let jsoc = jsoc_utc(unix).ok_or_else(|| format!("{rec}: no JSOC UTC stamp"))?;
    Ok((jsoc, unix))
}

fn fetch_cutout(
    jsoc_time: &str,
    band: &str,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let ds = format!("aia.lev1[{jsoc_time}/12s][? WAVELNTH={band} ?]");
    let process = format!(
        "n=1|im_patch,t_start={jsoc_time},t_stop={jsoc_time},t=1,r=1,c=1,cadence=12s,locunits=pixels,boxunits=pixels,t_ref={jsoc_time},x={x},y={y},width={width},height={height}"
    );
    let url = format!(
        "{}?ds={}&op=exp_request&protocol=fits&method=url_quick&format=json&process={}&requestor={}&notify={}",
        JSOC_FETCH,
        percent_encode(&ds),
        percent_encode(&process),
        percent_encode(REQUESTOR),
        percent_encode(REQUESTOR)
    );
    let body = fetch_raw_bytes(&url)
        .ok_or_else(|| format!("{JSOC_FETCH}: export request returned void"))?;
    let text = String::from_utf8_lossy(&body);
    let json = parse_json(&text).ok_or_else(|| "export request carries no JSON".to_string())?;
    let requestid = match &json {
        JsonVal::Obj(m) => match m.get("requestid") {
            Some(JsonVal::Str(s)) => s.clone(),
            _ => return Err(format!("export request returned no requestid: {text}")),
        },
        _ => return Err("export request carries no JSON object".to_string()),
    };
    let mut final_json: Option<JsonVal> = None;
    for _ in 0..120 {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let status_url = format!(
            "{}?op=exp_status&requestid={}&protocol=fits",
            JSOC_FETCH,
            percent_encode(&requestid)
        );
        let body = fetch_raw_bytes(&status_url)
            .ok_or_else(|| format!("{requestid}: status fetch returned void"))?;
        let text = String::from_utf8_lossy(&body);
        let json = parse_json(&text).ok_or_else(|| "exp_status carries no JSON".to_string())?;
        let status = jnum(&json, "status").unwrap_or(-1.0);
        if status == 0.0 {
            final_json = Some(json);
            break;
        }
        if status > 2.0 {
            return Err(format!("{requestid}: export status {status}"));
        }
    }
    let json = final_json.ok_or_else(|| format!("{requestid}: export stayed pending"))?;
    let dir = match &json {
        JsonVal::Obj(m) => match m.get("dir") {
            Some(JsonVal::Str(s)) => s.clone(),
            _ => return Err(format!("{requestid}: export dir absent")),
        },
        _ => return Err(format!("{requestid}: export response carries no object")),
    };
    let JsonVal::Obj(m) = &json else {
        return Err(format!("{requestid}: export response carries no object"));
    };
    let Some(JsonVal::Arr(data)) = m.get("data") else {
        return Err(format!("{requestid}: export data array absent"));
    };
    for entry in data {
        let JsonVal::Obj(em) = entry else { continue };
        let Some(JsonVal::Str(filename)) = em.get("filename") else {
            continue;
        };
        if !filename.contains("image_lev1") || filename.contains("spikes") {
            continue;
        }
        let dl_url = format!("{JSOC_DL}{dir}/{filename}");
        let bytes = fetch_raw_bytes(&dl_url)
            .ok_or_else(|| format!("{dl_url}: FITS download returned void"))?;
        return Ok(bytes);
    }
    Err(format!(
        "{requestid}: export returned no image_lev1 FITS (count {})",
        m.get("count")
            .and_then(|v| match v {
                JsonVal::Str(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("absent")
    ))
}

fn wcs_cd(header: &FitsHeader) -> Result<[[f64; 2]; 2], String> {
    if let (Some(a), Some(b), Some(c), Some(d)) = (
        header.f64("CD1_1"),
        header.f64("CD1_2"),
        header.f64("CD2_1"),
        header.f64("CD2_2"),
    ) {
        let cd = [[a, b], [c, d]];
        if cd.iter().flatten().all(|v| v.is_finite()) {
            return Ok(cd);
        }
    }
    let cdelt1 = header
        .f64("CDELT1")
        .ok_or("CDELT1 and CD matrix absent — the WCS stays unread")?;
    let cdelt2 = header
        .f64("CDELT2")
        .ok_or("CDELT2 and CD matrix absent — the WCS stays unread")?;
    if !cdelt1.is_finite() || !cdelt2.is_finite() {
        return Err("CDELT carries no finite step".to_string());
    }
    let pc_cards = ["PC1_1", "PC1_2", "PC2_1", "PC2_2"];
    let any_pc = pc_cards.iter().any(|k| header.f64(k).is_some());
    let mut cd = [[cdelt1, 0.0], [0.0, cdelt2]];
    if any_pc {
        for (idx, key) in pc_cards.iter().enumerate() {
            let v = header
                .f64(key)
                .ok_or_else(|| format!("{key} absent while another PC card is present"))?;
            if !v.is_finite() {
                return Err(format!("{key} carries no finite value"));
            }
            let row = idx / 2;
            let col = idx % 2;
            let scale = if col == 0 { cdelt1 } else { cdelt2 };
            cd[row][col] = v * scale;
        }
    }
    Ok(cd)
}

fn compile(
    buf: &[u8],
    requested_band: Option<u32>,
    lsk: &LeapSeconds,
) -> Result<(Vec<[f64; 6]>, usize, u32, f64), String> {
    let (_, off) = FitsHeader::parse(buf, 0).ok_or("the primary FITS header stays unread")?;
    let (img, _) = FitsCompressedImage::parse(buf, off)
        .ok_or("the compressed image extension stays unread")?;
    let (ext, _) = FitsHeader::parse(buf, off).ok_or("the compressed image header stays unread")?;
    if img.cmptype.trim() != "RICE_1" && img.cmptype.trim() != "GZIP_1" {
        return Err(format!(
            "ZCMPTYPE {} has no pixel arm in the FITS reader",
            img.cmptype
        ));
    }
    let dims = img.dims;
    if dims[0] == 0 || dims[1] == 0 || dims[2] != 1 {
        return Err(format!(
            "cutout dims {}x{}x{} are not a single 2D frame",
            dims[0], dims[1], dims[2]
        ));
    }
    let wave_raw = ext
        .f64("WAVELNTH")
        .ok_or("WAVELNTH absent in the FITS header — the band stays unnamed")?;
    if !wave_raw.is_finite() || wave_raw.fract() != 0.0 || wave_raw < 0.0 {
        return Err(format!("WAVELNTH {wave_raw} carries no integer band"));
    }
    let wave = wave_raw as u32;
    let band = band_component(wave).ok_or_else(|| format!("WAVELNTH {wave} is no AIA channel"))?;
    if let Some(req) = requested_band
        && req != wave
    {
        return Err(format!(
            "requested AIA {req} band but the cutout header says {wave}"
        ));
    }
    let t_obs = ext
        .str_unescaped("T_OBS")
        .ok_or("T_OBS absent — no fabricated epoch")?;
    let unix = iso_unix(&t_obs).ok_or_else(|| format!("T_OBS {t_obs} carries no ISO time"))?;
    let epoch = lsk
        .unix_to_tdb(unix)
        .ok_or_else(|| format!("T_OBS {t_obs} lies outside the leap table"))?;
    let ctype1 = ext
        .str_unescaped("CTYPE1")
        .ok_or_else(|| "CTYPE1 absent".to_string())?;
    let ctype2 = ext
        .str_unescaped("CTYPE2")
        .ok_or_else(|| "CTYPE2 absent".to_string())?;
    if ctype1.trim() != "HPLN-TAN" || ctype2.trim() != "HPLT-TAN" {
        return Err(format!(
            "CTYPE {ctype1}/{ctype2} is not the HPLN-TAN/HPLT-TAN contract"
        ));
    }
    let crval1 = ext
        .f64("CRVAL1")
        .ok_or("CRVAL1 absent — the WCS stays unread")?;
    let crval2 = ext
        .f64("CRVAL2")
        .ok_or("CRVAL2 absent — the WCS stays unread")?;
    let crpix1 = ext
        .f64("CRPIX1")
        .ok_or("CRPIX1 absent — the WCS stays unread")?;
    let crpix2 = ext
        .f64("CRPIX2")
        .ok_or("CRPIX2 absent — the WCS stays unread")?;
    let cd = wcs_cd(&ext)?;
    let tile_x = img.tile[0];
    let tile_y = img.tile[1];
    if tile_x == 0 || tile_y == 0 {
        return Err("ZTILE carries a zero tile axis".to_string());
    }
    let tiles_x = img.tiles_per_axis(0);
    let tiles_y = img.tiles_per_axis(1);
    let mut records = Vec::with_capacity(dims[0] * dims[1]);
    let mut present = 0usize;
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let row = img
                .tile_pixels(buf, [tx, ty, 0])
                .ok_or_else(|| format!("tile [{tx},{ty},0] stays undecodable"))?;
            for ly in 0..tile_y {
                let y = ty * tile_y + ly;
                if y >= dims[1] {
                    break;
                }
                for lx in 0..tile_x {
                    let x = tx * tile_x + lx;
                    if x >= dims[0] {
                        break;
                    }
                    let dx = x as f64 + 1.0 - crpix1;
                    let dy = y as f64 + 1.0 - crpix2;
                    let hpln = crval1 + cd[0][0] * dx + cd[0][1] * dy;
                    let hplt = crval2 + cd[1][0] * dx + cd[1][1] * dy;
                    if !hpln.is_finite() || !hplt.is_finite() {
                        return Err(format!("pixel ({x},{y}) has no finite WCS position"));
                    }
                    let raw = row[ly * tile_x + lx];
                    let val = img.pixel_value(raw).filter(|v| v.is_finite());
                    let mut rec = [0.0f64; 6];
                    rec[SLOT_X] = hpln;
                    rec[SLOT_Y] = hplt;
                    rec[SLOT_EPOCH] = epoch;
                    rec[SLOT_BAND] = band as f64;
                    match val {
                        Some(v) => {
                            rec[SLOT_VAL] = v;
                            rec[SLOT_PRESENCE] = 1.0;
                            present += 1;
                        }
                        None => rec[SLOT_PRESENCE] = 0.0,
                    }
                    records.push(rec);
                }
            }
        }
    }
    if present == 0 {
        return Err("no finite pixel landed in the cutout — the bin stays unwritten".to_string());
    }
    Ok((records, present, wave, epoch))
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = arg_value(args, "--out").ok_or("--out <aia_cutout.bin> absent — refused")?;
    let lsk = embedded_lsk().ok_or("the embedded leap-second table stays unread")?;
    let requested_band = match arg_value(args, "--band") {
        Some(text) => {
            let wave: u32 = text
                .parse()
                .map_err(|_| format!("--band {text} carries no integer"))?;
            if band_component(wave).is_none() {
                return Err(format!("--band {text} is no AIA channel"));
            }
            Some(wave)
        }
        None => None,
    };
    let (buf, source) = if let Some(path) = arg_value(args, "--input") {
        let bytes = std::fs::read(&path).map_err(|e| format!("read {path}: {e}"))?;
        (bytes, path)
    } else {
        let time_text =
            arg_value(args, "--time").ok_or("--time <ISO-8601 UTC> absent — refused")?;
        let time_unix = iso_unix(&time_text)
            .ok_or_else(|| format!("--time {time_text} carries no ISO-8601 UTC time"))?;
        let Some(band_wave) = requested_band else {
            return Err("--band <94|131|171|193|211|304|335> absent — refused".to_string());
        };
        let band_text = band_wave.to_string();
        let x = parse_u32(args, "--x")?;
        let y = parse_u32(args, "--y")?;
        let width = parse_u32(args, "--width")?;
        let height = parse_u32(args, "--height")?;
        if width == 0 || height == 0 {
            return Err("--width and --height carry a zero box".to_string());
        }
        if width > MAX_SIDE_PX || height > MAX_SIDE_PX {
            return Err(format!(
                "box {width}x{height} exceeds the {MAX_SIDE_PX} px side bound"
            ));
        }
        if width as u64 * height as u64 > MAX_PIXELS {
            return Err(format!(
                "box {width}x{height} exceeds the {MAX_PIXELS} pixel bound"
            ));
        }
        if x == 0 || y == 0 || x > 4096 || y > 4096 {
            return Err(format!(
                "--x {x} / --y {y} lies outside the 4096x4096 AIA frame"
            ));
        }
        let (jsoc_time, _) = closest_record(time_unix, &band_text)?;
        let bytes = fetch_cutout(&jsoc_time, &band_text, x, y, width, height)?;
        (bytes, format!("aia.lev1[{jsoc_time}] WAVELNTH={band_text}"))
    };
    if buf.len() < 80 || buf[0..8] != *b"SIMPLE  " {
        return Err(format!("{source}: bytes are not a FITS file"));
    }
    let raw_sha = sha256_hex(&buf);
    let (records, present, wave, epoch) = compile(&buf, requested_band, &lsk)?;
    let bin = write_bin(&records);
    if let Some(parent) = std::path::Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out, &bin).map_err(|e| format!("write {out}: {e}"))?;
    let read = std::fs::read(&out).map_err(|e| format!("read {out}: {e}"))?;
    if read != bin {
        return Err(format!("{out}: read-back differs from the compiled bytes"));
    }
    let back = parse_bin(&read).ok_or_else(|| format!("{out}: AICU read-back returned void"))?;
    if back.len() != records.len() {
        return Err(format!(
            "{out}: read-back carries {} of {} records",
            back.len(),
            records.len()
        ));
    }
    if bin.len() != 8 + records.len() * REC_BYTES {
        return Err(format!(
            "{out}: record stride does not match the AICU contract"
        ));
    }
    eprintln!(
        "{out}: {} pixels ({} present), AIA {} band, epoch_tdb {:.3}, {} B, raw_sha256 {raw_sha}, bin_sha256 {}",
        records.len(),
        present,
        wave,
        epoch,
        bin.len(),
        sha256_hex(&bin)
    );
    if ci_mode && !keep_local(CDN_TAG, &out) {
        return Err(format!("{out}: CDN upload returned void"));
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("aia_cutout_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsoc_utc_formats_a_known_epoch() {
        let unix = iso_unix("2024-05-10T12:00:14Z").unwrap();
        assert_eq!(jsoc_utc(unix).as_deref(), Some("2024.05.10_12:00:14_UTC"));
    }

    #[test]
    fn iso_time_keeps_fractional_seconds() {
        let a = iso_unix("2024-05-10T11:59:24Z").unwrap();
        let b = iso_unix("2024-05-10T11:59:24.573").unwrap();
        assert!((b - a - 0.573).abs() < 1e-9);
    }

    #[test]
    fn the_seven_bands_match_the_aia_contract() {
        let names: Vec<&str> = omegaflow::archivar::aia_cutout::BANDS
            .iter()
            .map(|(_, n)| *n)
            .collect();
        assert_eq!(names, vec!["94", "131", "171", "193", "211", "304", "335"]);
        assert_eq!(omegaflow::archivar::aia_cutout::MAGIC, *b"AICU");
    }
}
