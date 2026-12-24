use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::lsk::days_from_civil;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;
use omegaflow::inflate::gunzip;

const BASE: &str =
    "https://www.ngdc.noaa.gov/stp/space-weather/solar-data/solar-features/solar-radio";
const CDN_TAG: &str = "www.ngdc.noaa.gov";

const SRS_MAGIC: [u8; 4] = *b"SRS1";
const SRS_RECORD_BYTES: usize = 826;
const SRS_BAND_BYTES: usize = 401;
const SRS_HEADER_BYTES: usize = 24;

const APL_MAGIC: [u8; 4] = *b"APL1";
const APL_HEADER_CHARS: usize = 18;
const APL_FIELD_CHARS: usize = 7;
const APL_CHANNELS: usize = 8;
const APL_FREQS_MHZ: [&str; APL_CHANNELS] =
    ["245", "410", "610", "1415", "2695", "4995", "8800", "15400"];

const CUL_MAGIC: [u8; 4] = *b"CUL1";
const CULGOORA_HEADER: &str = "CULGOORA RADIOSPECTROGRAPH OBSERVATIONS";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn opt_i64(args: &[String], name: &str) -> Result<i64, String> {
    let raw = arg_value(args, name).ok_or_else(|| format!("{name} absent — refused"))?;
    raw.parse::<i64>()
        .map_err(|_| format!("{name} {raw} carries no integer"))
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

fn valid_date(year: i64, month: i64, day: i64) -> bool {
    (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month)
}

fn civil_unix(year: i64, month: i64, day: i64, seconds: f64) -> Result<f64, String> {
    if !valid_date(year, month, day) {
        return Err(format!(
            "date {year}-{month:02}-{day:02} lies outside the calendar"
        ));
    }
    let days = days_from_civil(year, month, day)
        .ok_or_else(|| format!("date {year}-{month:02}-{day:02} carries no day number"))?;
    Ok(days as f64 * 86_400.0 + seconds)
}

fn be_u16(bytes: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([bytes[off], bytes[off + 1]])
}

fn month_abbrev(month: i64) -> Result<&'static str, String> {
    match month {
        1 => Ok("jan"),
        2 => Ok("feb"),
        3 => Ok("mar"),
        4 => Ok("apr"),
        5 => Ok("may"),
        6 => Ok("jun"),
        7 => Ok("jul"),
        8 => Ok("aug"),
        9 => Ok("sep"),
        10 => Ok("oct"),
        11 => Ok("nov"),
        12 => Ok("dec"),
        _ => Err(format!("month {month} lies outside 1..=12")),
    }
}

fn month_name_upper(month: i64) -> Result<&'static str, String> {
    match month {
        1 => Ok("JANUARY"),
        2 => Ok("FEBRUARY"),
        3 => Ok("MARCH"),
        4 => Ok("APRIL"),
        5 => Ok("MAY"),
        6 => Ok("JUNE"),
        7 => Ok("JULY"),
        8 => Ok("AUGUST"),
        9 => Ok("SEPTEMBER"),
        10 => Ok("OCTOBER"),
        11 => Ok("NOVEMBER"),
        12 => Ok("DECEMBER"),
        _ => Err(format!("month {month} lies outside 1..=12")),
    }
}

fn srs_site_prefix(site: &str) -> Result<&'static str, String> {
    match site {
        "san-vito" => Ok("sv"),
        "learmonth" => Ok("lm"),
        _ => Err(format!("srs site {site} is not san-vito or learmonth")),
    }
}

fn srs_url(site: &str, year: i64, month: i64, day: i64) -> Result<String, String> {
    if !valid_date(year, month, day) {
        return Err(format!(
            "date {year}-{month:02}-{day:02} lies outside the calendar"
        ));
    }
    let prefix = srs_site_prefix(site)?;
    let yy = year.rem_euclid(100);
    Ok(format!(
        "{BASE}/rstn-spectral/{site}/{year}/{month:02}/{prefix}{yy:02}{month:02}{day:02}.srs.gz"
    ))
}

fn apl_url(site: &str, year: i64, month: i64, day: i64) -> Result<String, String> {
    if site != "learmonth" {
        return Err(format!("apl site {site} is not learmonth"));
    }
    if !valid_date(year, month, day) {
        return Err(format!(
            "date {year}-{month:02}-{day:02} lies outside the calendar"
        ));
    }
    let mon = month_abbrev(month)?;
    let yy = year.rem_euclid(100);
    Ok(format!(
        "{BASE}/rstn-1-second/{site}/{year}/{month:02}/{day:02}{mon}{yy:02}.apl.gz"
    ))
}

fn culgoora_url(year: i64, month: i64) -> Result<String, String> {
    if !(1..=12).contains(&month) {
        return Err(format!("month {month} lies outside 1..=12"));
    }
    Ok(format!(
        "{BASE}/radio-bursts/reports/culgoora/solar-radio_culgoora_{year}{month:02}.txt"
    ))
}

#[derive(Clone, Debug, PartialEq)]
struct SrsRecord {
    raw: Vec<u8>,
}

fn validate_srs_record(raw: &[u8], index: usize) -> Result<(), String> {
    if raw.len() != SRS_RECORD_BYTES || raw.len() != SRS_HEADER_BYTES + 2 * SRS_BAND_BYTES {
        return Err(format!(
            "SRS record {index}: {} B, expected {SRS_RECORD_BYTES}",
            raw.len()
        ));
    }
    if raw[7] != 2 {
        return Err(format!(
            "SRS record {index}: band count {} is not 2",
            raw[7]
        ));
    }
    let a_start = be_u16(raw, 8);
    let a_end = be_u16(raw, 10);
    let a_count = be_u16(raw, 12);
    let b_start = be_u16(raw, 16);
    let b_end = be_u16(raw, 18);
    let b_count = be_u16(raw, 20);
    if a_count as usize != SRS_BAND_BYTES || b_count as usize != SRS_BAND_BYTES {
        return Err(format!(
            "SRS record {index}: band data counts {a_count}/{b_count}, expected {SRS_BAND_BYTES}"
        ));
    }
    if a_start >= a_end || b_start >= b_end {
        return Err(format!(
            "SRS record {index}: frequency edges A {a_start}..{a_end}, B {b_start}..{b_end}"
        ));
    }
    let month = raw[1] as i64;
    let day = raw[2] as i64;
    let year = 2000 + raw[0] as i64;
    let hour = raw[3] as i64;
    let minute = raw[4] as i64;
    let second = raw[5] as i64;
    let site = raw[6];
    if !(1..=4).contains(&site) {
        return Err(format!(
            "SRS record {index}: site {site} lies outside 1..=4"
        ));
    }
    if !valid_date(year, month, day) {
        return Err(format!(
            "SRS record {index}: date {year}-{month:02}-{day:02} lies outside the calendar"
        ));
    }
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return Err(format!(
            "SRS record {index}: time {hour:02}:{minute:02}:{second:02} lies outside the clock"
        ));
    }
    Ok(())
}

fn parse_srs(raw: &[u8]) -> Result<Vec<SrsRecord>, String> {
    if raw.is_empty() || raw.len() % SRS_RECORD_BYTES != 0 {
        return Err(format!(
            "SRS body {} B is not a whole number of {SRS_RECORD_BYTES}-byte records",
            raw.len()
        ));
    }
    let n = raw.len() / SRS_RECORD_BYTES;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let off = i * SRS_RECORD_BYTES;
        let rec = &raw[off..off + SRS_RECORD_BYTES];
        validate_srs_record(rec, i)?;
        out.push(SrsRecord { raw: rec.to_vec() });
    }
    Ok(out)
}

fn write_srs_bin(records: &[SrsRecord]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + records.len() * SRS_RECORD_BYTES);
    buf.extend_from_slice(&SRS_MAGIC);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for rec in records {
        buf.extend_from_slice(&rec.raw);
    }
    buf
}

fn parse_srs_bin(bytes: &[u8]) -> Result<Vec<SrsRecord>, String> {
    if bytes.len() < 8 || bytes[0..4] != SRS_MAGIC {
        return Err("SRS asset magic is absent".to_string());
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let expected = 8usize
        .checked_add(
            n.checked_mul(SRS_RECORD_BYTES)
                .ok_or("SRS asset record count overflows")?,
        )
        .ok_or("SRS asset size overflows")?;
    if bytes.len() != expected {
        return Err(format!(
            "SRS asset length {} B, expected {expected} B for {n} records",
            bytes.len()
        ));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let off = 8 + i * SRS_RECORD_BYTES;
        let rec = &bytes[off..off + SRS_RECORD_BYTES];
        validate_srs_record(rec, i)?;
        out.push(SrsRecord { raw: rec.to_vec() });
    }
    Ok(out)
}

fn srs_record_time(raw: &[u8]) -> Result<f64, String> {
    let year = 2000 + raw[0] as i64;
    let month = raw[1] as i64;
    let day = raw[2] as i64;
    let secs = raw[3] as f64 * 3600.0 + raw[4] as f64 * 60.0 + raw[5] as f64;
    civil_unix(year, month, day, secs)
}

#[derive(Clone, Debug, PartialEq)]
struct AplRecord {
    station: [u8; 4],
    t_unix: f64,
    values: [Option<f64>; APL_CHANNELS],
}

fn parse_digits(s: &str, name: &str) -> Result<i64, String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("{name} {s:?} carries no digits"));
    }
    s.parse::<i64>()
        .map_err(|_| format!("{name} {s:?} carries no integer"))
}

fn parse_apl_text(text: &str) -> Result<Vec<AplRecord>, String> {
    let mut out = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let lineno = idx + 1;
        if !line.is_ascii() {
            return Err(format!("APL line {lineno}: body carries non-ASCII bytes"));
        }
        if line.len() != APL_HEADER_CHARS + APL_CHANNELS * APL_FIELD_CHARS {
            return Err(format!(
                "APL line {lineno}: {} chars, expected {}",
                line.len(),
                APL_HEADER_CHARS + APL_CHANNELS * APL_FIELD_CHARS
            ));
        }
        let head = &line[..APL_HEADER_CHARS];
        let bytes = head.as_bytes();
        if !bytes[..4].iter().all(|b| b.is_ascii_alphanumeric()) {
            return Err(format!(
                "APL line {lineno}: station code is not alphanumeric"
            ));
        }
        if !bytes[4..18].iter().all(|b| b.is_ascii_digit()) {
            return Err(format!("APL line {lineno}: timestamp carries non-digits"));
        }
        let year = parse_digits(&head[4..8], "year")?;
        let month = parse_digits(&head[8..10], "month")?;
        let day = parse_digits(&head[10..12], "day")?;
        let hour = parse_digits(&head[12..14], "hour")?;
        let minute = parse_digits(&head[14..16], "minute")?;
        let second = parse_digits(&head[16..18], "second")?;
        if !valid_date(year, month, day) {
            return Err(format!(
                "APL line {lineno}: date {year}-{month:02}-{day:02} lies outside the calendar"
            ));
        }
        if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
            return Err(format!(
                "APL line {lineno}: time {hour:02}:{minute:02}:{second:02} lies outside the clock"
            ));
        }
        let t_unix = civil_unix(
            year,
            month,
            day,
            hour as f64 * 3600.0 + minute as f64 * 60.0 + second as f64,
        )?;
        let mut station = [0u8; 4];
        station.copy_from_slice(&bytes[..4]);
        let mut values = [None; APL_CHANNELS];
        for (j, slot) in values.iter_mut().enumerate() {
            let start = APL_HEADER_CHARS + j * APL_FIELD_CHARS;
            let raw = line[start..start + APL_FIELD_CHARS].trim();
            if raw.is_empty() {
                continue;
            }
            let value = raw
                .parse::<f64>()
                .map_err(|_| format!("APL line {lineno}: channel {j} {raw:?} carries no number"))?;
            if !value.is_finite() {
                return Err(format!("APL line {lineno}: channel {j} is not finite"));
            }
            *slot = Some(value);
        }
        out.push(AplRecord {
            station,
            t_unix,
            values,
        });
    }
    Ok(out)
}

fn write_apl_bin(records: &[AplRecord]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&APL_MAGIC);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for rec in records {
        buf.extend_from_slice(&rec.station);
        buf.extend_from_slice(&rec.t_unix.to_le_bytes());
        let mut mask = 0u8;
        for (j, value) in rec.values.iter().enumerate() {
            if value.is_some() {
                mask |= 1 << j;
            }
        }
        buf.push(mask);
        for value in rec.values.iter().flatten() {
            buf.extend_from_slice(&value.to_le_bytes());
        }
    }
    buf
}

struct ByteReader<'a> {
    bytes: &'a [u8],
    off: usize,
}

impl<'a> ByteReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        ByteReader { bytes, off: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.off.checked_add(n).ok_or("asset offset overflows")?;
        let slice = self
            .bytes
            .get(self.off..end)
            .ok_or("asset ends before its declared fields")?;
        self.off = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn f64(&mut self) -> Result<f64, String> {
        let b = self.take(8)?;
        let value = f64::from_le_bytes(b.try_into().unwrap());
        if !value.is_finite() {
            return Err("asset carries a non-finite field".to_string());
        }
        Ok(value)
    }
}

fn parse_apl_bin(bytes: &[u8]) -> Result<Vec<AplRecord>, String> {
    let mut r = ByteReader::new(bytes);
    if r.take(4)? != APL_MAGIC {
        return Err("APL asset magic is absent".to_string());
    }
    let n = u32::from_le_bytes(r.take(4)?.try_into().unwrap()) as usize;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let station_bytes = r.take(4)?;
        let mut station = [0u8; 4];
        station.copy_from_slice(station_bytes);
        if !station.iter().all(|b| b.is_ascii_alphanumeric()) {
            return Err("APL asset station code is not alphanumeric".to_string());
        }
        let t_unix = r.f64()?;
        let mask = r.u8()?;
        let mut values = [None; APL_CHANNELS];
        for (j, slot) in values.iter_mut().enumerate() {
            if mask & (1 << j) != 0 {
                *slot = Some(r.f64()?);
            }
        }
        out.push(AplRecord {
            station,
            t_unix,
            values,
        });
    }
    if r.off != bytes.len() {
        return Err(format!(
            "APL asset carries {} trailing bytes",
            bytes.len() - r.off
        ));
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
struct CulRecord {
    t_start: f64,
    t_end: f64,
    start_suffix: u8,
    end_suffix: u8,
    window_start_min: Option<u16>,
    window_end_min: Option<u16>,
    site: [u8; 4],
    event_type: String,
    code: Option<String>,
    count: Option<u8>,
    freq_low_mhz: Option<f64>,
    freq_low_flag: Option<String>,
    freq_high_mhz: Option<f64>,
    freq_high_flag: Option<String>,
    note: Option<String>,
}

fn parse_hhmm(token: &str, allow_24: bool) -> Result<u16, String> {
    if token.len() != 4 || !token.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("window token {token:?} is not HHMM"));
    }
    let hh = parse_digits(&token[0..2], "hour")?;
    let mm = parse_digits(&token[2..4], "minute")?;
    if hh == 24 && mm == 0 && allow_24 {
        return Ok(1440);
    }
    if !(0..24).contains(&hh) || !(0..60).contains(&mm) {
        return Err(format!("window token {token:?} lies outside the clock"));
    }
    Ok((hh * 60 + mm) as u16)
}

fn parse_cul_time(token: &str, allow_24: bool) -> Result<f64, String> {
    if token.len() != 6
        || !token[0..4].bytes().all(|b| b.is_ascii_digit())
        || token.as_bytes()[4] != b'.'
        || !token.as_bytes()[5].is_ascii_digit()
    {
        return Err(format!("event time token {token:?} is not HHMM.S"));
    }
    let hh = parse_digits(&token[0..2], "hour")?;
    let mm = parse_digits(&token[2..4], "minute")?;
    let tenth = parse_digits(&token[5..6], "tenth")? as f64;
    if hh == 24 && mm == 0 && tenth == 0.0 && allow_24 {
        return Ok(86_400.0);
    }
    if !(0..24).contains(&hh) || !(0..60).contains(&mm) {
        return Err(format!("event time token {token:?} lies outside the clock"));
    }
    Ok(hh as f64 * 3600.0 + mm as f64 * 60.0 + tenth * 6.0)
}

fn parse_suffix(byte: u8) -> Result<u8, String> {
    if byte == b' ' {
        Ok(0)
    } else if byte.is_ascii_graphic() {
        Ok(byte)
    } else {
        Err(format!("event time suffix byte {byte} is not printable"))
    }
}

fn read_asset_suffix(byte: u8) -> Result<u8, String> {
    if byte == 0 || byte.is_ascii_graphic() {
        Ok(byte)
    } else {
        Err(format!(
            "asset time suffix byte {byte} is not 0 or printable"
        ))
    }
}

fn parse_freq_token(token: &str, name: &str) -> Result<(Option<f64>, Option<String>), String> {
    let token = token.trim();
    if token.is_empty() {
        return Ok((None, None));
    }
    let cut = token
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(token.len());
    let (num, flag) = token.split_at(cut);
    if num.is_empty() {
        return Err(format!("{name} token {token:?} carries no number"));
    }
    let value = num
        .parse::<f64>()
        .map_err(|_| format!("{name} token {token:?} carries no number"))?;
    if !value.is_finite() {
        return Err(format!("{name} token {token:?} is not finite"));
    }
    let flag = flag.trim();
    Ok((
        Some(value),
        if flag.is_empty() {
            None
        } else {
            Some(flag.to_string())
        },
    ))
}

fn parse_culgoora_text(text: &str) -> Result<(Vec<CulRecord>, usize), String> {
    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or("Culgoora report is empty")?
        .trim_end_matches('\r');
    if !header.starts_with(CULGOORA_HEADER) {
        return Err(format!(
            "Culgoora report header {header:?} does not carry {CULGOORA_HEADER:?}"
        ));
    }
    let mut out = Vec::new();
    let mut fragments = 0usize;
    for (idx, raw_line) in lines.enumerate() {
        let line = raw_line.trim_end_matches('\r');
        let lineno = idx + 2;
        if line.trim().is_empty() {
            continue;
        }
        if !line.is_ascii() {
            return Err(format!(
                "Culgoora line {lineno}: body carries non-ASCII bytes"
            ));
        }
        if line.len() < 24 {
            return Err(format!(
                "Culgoora line {lineno}: {} chars below 24",
                line.len()
            ));
        }
        let date_raw = &line[0..6];
        let year = 2000 + parse_digits(&date_raw[0..2], "year")?;
        let month = parse_digits(&date_raw[2..4], "month")?;
        let day = parse_digits(&date_raw[4..6], "day")?;
        if !valid_date(year, month, day) {
            return Err(format!(
                "Culgoora line {lineno}: date {year}-{month:02}-{day:02} lies outside the calendar"
            ));
        }
        if line.as_bytes()[20..24] != *b"CULG" {
            return Err(format!(
                "Culgoora line {lineno}: site {:?} is not CULG",
                &line[20..24]
            ));
        }
        if line.len() == 24 {
            fragments += 1;
            continue;
        }
        if line.len() < 82 {
            return Err(format!(
                "Culgoora line {lineno}: {} chars below the event layout",
                line.len()
            ));
        }
        let win_a = line[8..12].trim();
        let win_b = line[13..17].trim();
        let (window_start_min, window_end_min) = match (win_a.is_empty(), win_b.is_empty()) {
            (true, true) => (None, None),
            (false, false) => (
                Some(parse_hhmm(win_a, false)?),
                Some(parse_hhmm(win_b, true)?),
            ),
            _ => {
                return Err(format!(
                    "Culgoora line {lineno}: half a patrol window ({win_a:?}..{win_b:?})"
                ));
            }
        };
        let start_token = &line[27..33];
        let end_token = &line[37..43];
        let start_suffix = parse_suffix(line.as_bytes()[33])?;
        let end_suffix = parse_suffix(line.as_bytes()[43])?;
        let t_start = civil_unix(year, month, day, parse_cul_time(start_token, false)?)?;
        let t_end = civil_unix(year, month, day, parse_cul_time(end_token, true)?)?;
        let event_type = line[44..53].trim().to_string();
        if event_type.is_empty() {
            return Err(format!("Culgoora line {lineno}: event type is absent"));
        }
        let code = line[53..60].trim();
        let code = if code.is_empty() {
            None
        } else {
            Some(code.to_string())
        };
        let count_raw = line[69..71].trim();
        let count = if count_raw.is_empty() {
            None
        } else {
            let v = parse_digits(count_raw, "count")?;
            if v > u8::MAX as i64 {
                return Err(format!("Culgoora line {lineno}: count {v} exceeds a byte"));
            }
            Some(v as u8)
        };
        let (freq_low_mhz, freq_low_flag) = parse_freq_token(&line[76..82], "low frequency")?;
        let high_field = if line.len() > 83 {
            &line[83..line.len().min(90)]
        } else {
            ""
        };
        let (freq_high_mhz, freq_high_flag) = parse_freq_token(high_field, "high frequency")?;
        let note = if line.len() > 90 {
            line[90..].trim()
        } else {
            ""
        };
        let note = if note.is_empty() {
            None
        } else {
            Some(note.to_string())
        };
        let mut site = [0u8; 4];
        site.copy_from_slice(&line.as_bytes()[20..24]);
        out.push(CulRecord {
            t_start,
            t_end,
            start_suffix,
            end_suffix,
            window_start_min,
            window_end_min,
            site,
            event_type,
            code,
            count,
            freq_low_mhz,
            freq_low_flag,
            freq_high_mhz,
            freq_high_flag,
            note,
        });
    }
    Ok((out, fragments))
}

fn push_str_u8(buf: &mut Vec<u8>, s: &str) -> Result<(), String> {
    if s.len() > u8::MAX as usize {
        return Err(format!("string of {} bytes exceeds a u8 length", s.len()));
    }
    buf.push(s.len() as u8);
    buf.extend_from_slice(s.as_bytes());
    Ok(())
}

fn push_opt_str_u8(buf: &mut Vec<u8>, s: &Option<String>) -> Result<(), String> {
    match s {
        Some(v) => {
            buf.push(1);
            push_str_u8(buf, v)
        }
        None => {
            buf.push(0);
            Ok(())
        }
    }
}

fn push_opt_str_u16(buf: &mut Vec<u8>, s: &Option<String>) -> Result<(), String> {
    match s {
        Some(v) => {
            if v.len() > u16::MAX as usize {
                return Err(format!("string of {} bytes exceeds a u16 length", v.len()));
            }
            buf.extend_from_slice(&(v.len() as u16).to_le_bytes());
            buf.extend_from_slice(v.as_bytes());
            Ok(())
        }
        None => {
            buf.extend_from_slice(&0u16.to_le_bytes());
            Ok(())
        }
    }
}

fn read_str_u8(r: &mut ByteReader<'_>) -> Result<String, String> {
    let n = r.u8()? as usize;
    let bytes = r.take(n)?;
    String::from_utf8(bytes.to_vec()).map_err(|_| "asset string is not UTF-8".to_string())
}

fn read_opt_str_u8(r: &mut ByteReader<'_>) -> Result<Option<String>, String> {
    match r.u8()? {
        0 => Ok(None),
        1 => Ok(Some(read_str_u8(r)?)),
        tag => Err(format!("asset option tag {tag} is not 0 or 1")),
    }
}

fn read_opt_str_u16(r: &mut ByteReader<'_>) -> Result<Option<String>, String> {
    let n = r.u16()? as usize;
    if n == 0 {
        return Ok(None);
    }
    let bytes = r.take(n)?;
    Ok(Some(
        String::from_utf8(bytes.to_vec()).map_err(|_| "asset note is not UTF-8".to_string())?,
    ))
}

fn write_cul_bin(records: &[CulRecord]) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&CUL_MAGIC);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for rec in records {
        buf.extend_from_slice(&rec.t_start.to_le_bytes());
        buf.extend_from_slice(&rec.t_end.to_le_bytes());
        buf.push(rec.start_suffix);
        buf.push(rec.end_suffix);
        let mut win_flags = 0u8;
        if rec.window_start_min.is_some() {
            win_flags |= 1;
        }
        if rec.window_end_min.is_some() {
            win_flags |= 2;
        }
        buf.push(win_flags);
        if let Some(v) = rec.window_start_min {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        if let Some(v) = rec.window_end_min {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.extend_from_slice(&rec.site);
        push_str_u8(&mut buf, &rec.event_type)?;
        push_opt_str_u8(&mut buf, &rec.code)?;
        match rec.count {
            Some(v) => {
                buf.push(1);
                buf.push(v);
            }
            None => buf.push(0),
        }
        match rec.freq_low_mhz {
            Some(v) => {
                buf.push(1);
                buf.extend_from_slice(&v.to_le_bytes());
                push_opt_str_u8(&mut buf, &rec.freq_low_flag)?;
            }
            None => {
                buf.push(0);
                if rec.freq_low_flag.is_some() {
                    return Err("Culgoora low-frequency flag without a frequency".to_string());
                }
            }
        }
        match rec.freq_high_mhz {
            Some(v) => {
                buf.push(1);
                buf.extend_from_slice(&v.to_le_bytes());
                push_opt_str_u8(&mut buf, &rec.freq_high_flag)?;
            }
            None => {
                buf.push(0);
                if rec.freq_high_flag.is_some() {
                    return Err("Culgoora high-frequency flag without a frequency".to_string());
                }
            }
        }
        push_opt_str_u16(&mut buf, &rec.note)?;
    }
    Ok(buf)
}

fn parse_cul_bin(bytes: &[u8]) -> Result<Vec<CulRecord>, String> {
    let mut r = ByteReader::new(bytes);
    if r.take(4)? != CUL_MAGIC {
        return Err("CUL asset magic is absent".to_string());
    }
    let n = u32::from_le_bytes(r.take(4)?.try_into().unwrap()) as usize;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let t_start = r.f64()?;
        let t_end = r.f64()?;
        let start_suffix = read_asset_suffix(r.u8()?)?;
        let end_suffix = read_asset_suffix(r.u8()?)?;
        let win_flags = r.u8()?;
        if win_flags & !0x03 != 0 {
            return Err("CUL asset carries unknown window flag bits".to_string());
        }
        let window_start_min = if win_flags & 1 != 0 {
            Some(r.u16()?)
        } else {
            None
        };
        let window_end_min = if win_flags & 2 != 0 {
            Some(r.u16()?)
        } else {
            None
        };
        let site_bytes = r.take(4)?;
        let mut site = [0u8; 4];
        site.copy_from_slice(site_bytes);
        if &site != b"CULG" {
            return Err("CUL asset site is not CULG".to_string());
        }
        let event_type = read_str_u8(&mut r)?;
        if event_type.is_empty() {
            return Err("CUL asset event type is absent".to_string());
        }
        let code = read_opt_str_u8(&mut r)?;
        let count = match r.u8()? {
            0 => None,
            1 => Some(r.u8()?),
            tag => return Err(format!("CUL asset count tag {tag} is not 0 or 1")),
        };
        let (freq_low_mhz, freq_low_flag) = match r.u8()? {
            0 => (None, None),
            1 => (Some(r.f64()?), read_opt_str_u8(&mut r)?),
            tag => return Err(format!("CUL asset low-frequency tag {tag} is not 0 or 1")),
        };
        let (freq_high_mhz, freq_high_flag) = match r.u8()? {
            0 => (None, None),
            1 => (Some(r.f64()?), read_opt_str_u8(&mut r)?),
            tag => return Err(format!("CUL asset high-frequency tag {tag} is not 0 or 1")),
        };
        let note = read_opt_str_u16(&mut r)?;
        out.push(CulRecord {
            t_start,
            t_end,
            start_suffix,
            end_suffix,
            window_start_min,
            window_end_min,
            site,
            event_type,
            code,
            count,
            freq_low_mhz,
            freq_low_flag,
            freq_high_mhz,
            freq_high_flag,
            note,
        });
    }
    if r.off != bytes.len() {
        return Err(format!(
            "CUL asset carries {} trailing bytes",
            bytes.len() - r.off
        ));
    }
    Ok(out)
}

fn read_input(path: &str, gzip_required: bool) -> Result<Vec<u8>, String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let is_gz = raw.len() >= 2 && raw[0] == 0x1f && raw[1] == 0x8b;
    if gzip_required {
        if !is_gz {
            return Err(format!("{path}: not gzip — the file contract is gzip"));
        }
        return gunzip(&raw).ok_or_else(|| format!("{path}: gunzip returned void"));
    }
    Ok(raw)
}

fn fetch_body(url: &str, gzip_required: bool) -> Result<Vec<u8>, String> {
    let raw = fetch_raw_bytes(url).ok_or_else(|| format!("{url}: fetch returned void"))?;
    if gzip_required {
        if raw.len() < 2 || raw[0] != 0x1f || raw[1] != 0x8b {
            return Err(format!("{url}: response is not gzip"));
        }
        return gunzip(&raw).ok_or_else(|| format!("{url}: gunzip returned void"));
    }
    Ok(raw)
}

fn write_asset(out: &str, bytes: &[u8], ci_mode: bool) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(out).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(out, bytes).map_err(|e| format!("write {out}: {e}"))?;
    let back = std::fs::read(out).map_err(|e| format!("read {out}: {e}"))?;
    if back != bytes {
        return Err(format!("{out}: read-back differs from the compiled bytes"));
    }
    if ci_mode && !keep_local(CDN_TAG, out) {
        return Err(format!("{out}: CDN upload returned void"));
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let month_batch = args.iter().any(|a| a == "--month-batch");
    let absent_ok = args.iter().any(|a| a == "--absent-ok");
    let out = arg_value(args, "--out").ok_or("--out <swpc_radio.bin> absent — refused")?;
    let product =
        arg_value(args, "--product").ok_or("--product <srs|apl|culgoora> absent — refused")?;
    let file = arg_value(args, "--file");

    match product.as_str() {
        "srs" => {
            let (records, origin) = if let Some(path) = file {
                if month_batch {
                    return Err("--month-batch takes no --file".to_string());
                }
                let raw = read_input(&path, true)?;
                (parse_srs(&raw)?, path)
            } else if month_batch {
                let site = arg_value(args, "--site").ok_or("--site absent — refused")?;
                let year = opt_i64(args, "--year")?;
                let month = opt_i64(args, "--month")?;
                if !(1..=12).contains(&month) {
                    return Err(format!("month {month} lies outside 1..=12"));
                }
                let mut all = Vec::new();
                let mut absent_days = 0usize;
                for day in 1..=days_in_month(year, month) {
                    let url = srs_url(&site, year, month, day)?;
                    let Some(gz) = fetch_raw_bytes(&url) else {
                        eprintln!("absent {url}");
                        absent_days += 1;
                        continue;
                    };
                    if gz.len() < 2 || gz[0] != 0x1f || gz[1] != 0x8b {
                        return Err(format!("{url}: response is not gzip"));
                    }
                    let raw = gunzip(&gz).ok_or_else(|| format!("{url}: gunzip returned void"))?;
                    let recs = parse_srs(&raw)?;
                    eprintln!("day {year}-{month:02}-{day:02}: {} records", recs.len());
                    all.extend(recs);
                }
                if all.is_empty() {
                    eprintln!(
                        "{out}: no SRS records in {year}-{month:02} ({absent_days} absent days) — the asset stays unwritten"
                    );
                    return Ok(());
                }
                let origin = format!("{site} {year}-{month:02} ({absent_days} absent days)");
                (all, origin)
            } else {
                let site = arg_value(args, "--site").ok_or("--site absent — refused")?;
                let year = opt_i64(args, "--year")?;
                let month = opt_i64(args, "--month")?;
                let day = opt_i64(args, "--day")?;
                let url = srs_url(&site, year, month, day)?;
                let body = fetch_body(&url, true)?;
                (parse_srs(&body)?, url)
            };
            if records.is_empty() {
                return Err(format!(
                    "{origin}: no SRS records — the asset stays unwritten"
                ));
            }
            let first = srs_record_time(&records[0].raw)?;
            let last = srs_record_time(&records[records.len() - 1].raw)?;
            let site = records[0].raw[6];
            let bytes = write_srs_bin(&records);
            parse_srs_bin(&bytes)?;
            write_asset(&out, &bytes, ci_mode)?;
            eprintln!(
                "{out}: SRS {} records ({} B), site {} , unix {:.0}..{:.0}, sha256 {}",
                records.len(),
                bytes.len(),
                site,
                first,
                last,
                sha256_hex(&bytes)
            );
            eprintln!("origin {origin}");
        }
        "apl" => {
            let (records, origin) = if let Some(path) = file {
                if month_batch {
                    return Err("--month-batch takes no --file".to_string());
                }
                let raw = read_input(&path, true)?;
                let text = std::str::from_utf8(&raw)
                    .map_err(|_| format!("{path}: APL body is not UTF-8"))?;
                (parse_apl_text(text)?, path)
            } else if month_batch {
                let site = arg_value(args, "--site").ok_or("--site absent — refused")?;
                let year = opt_i64(args, "--year")?;
                let month = opt_i64(args, "--month")?;
                if !(1..=12).contains(&month) {
                    return Err(format!("month {month} lies outside 1..=12"));
                }
                let mut all = Vec::new();
                let mut absent_days = 0usize;
                for day in 1..=days_in_month(year, month) {
                    let url = apl_url(&site, year, month, day)?;
                    let Some(gz) = fetch_raw_bytes(&url) else {
                        eprintln!("absent {url}");
                        absent_days += 1;
                        continue;
                    };
                    if gz.len() < 2 || gz[0] != 0x1f || gz[1] != 0x8b {
                        return Err(format!("{url}: response is not gzip"));
                    }
                    let raw = gunzip(&gz).ok_or_else(|| format!("{url}: gunzip returned void"))?;
                    let text = std::str::from_utf8(&raw)
                        .map_err(|_| format!("{url}: APL body is not UTF-8"))?;
                    let recs = parse_apl_text(text)?;
                    if recs.is_empty() {
                        return Err(format!("{url}: no APL records"));
                    }
                    eprintln!("day {year}-{month:02}-{day:02}: {} records", recs.len());
                    all.extend(recs);
                }
                if all.is_empty() {
                    eprintln!(
                        "{out}: no APL records in {year}-{month:02} ({absent_days} absent days) — the asset stays unwritten"
                    );
                    return Ok(());
                }
                let origin = format!("{site} {year}-{month:02} ({absent_days} absent days)");
                (all, origin)
            } else {
                let site = arg_value(args, "--site").ok_or("--site absent — refused")?;
                let year = opt_i64(args, "--year")?;
                let month = opt_i64(args, "--month")?;
                let day = opt_i64(args, "--day")?;
                let url = apl_url(&site, year, month, day)?;
                let body = fetch_body(&url, true)?;
                let text = std::str::from_utf8(&body)
                    .map_err(|_| format!("{url}: APL body is not UTF-8"))?;
                (parse_apl_text(text)?, url)
            };
            if records.is_empty() {
                return Err(format!(
                    "{origin}: no APL records — the asset stays unwritten"
                ));
            }
            let missing: Vec<usize> = (0..APL_CHANNELS)
                .map(|j| records.iter().filter(|r| r.values[j].is_none()).count())
                .collect();
            let bytes = write_apl_bin(&records);
            parse_apl_bin(&bytes)?;
            write_asset(&out, &bytes, ci_mode)?;
            eprintln!(
                "{out}: APL {} records ({} B), unix {:.0}..{:.0}, sha256 {}",
                records.len(),
                bytes.len(),
                records[0].t_unix,
                records[records.len() - 1].t_unix,
                sha256_hex(&bytes)
            );
            for (j, freq) in APL_FREQS_MHZ.iter().enumerate() {
                eprintln!("  {freq} MHz: {} absent", missing[j]);
            }
            eprintln!("origin {origin}");
        }
        "culgoora" => {
            let (raw, origin, expected_header) = if let Some(path) = file {
                (read_input(&path, false)?, path, None)
            } else {
                let year = opt_i64(args, "--year")?;
                let month = opt_i64(args, "--month")?;
                let url = culgoora_url(year, month)?;
                let Some(body) = fetch_raw_bytes(&url) else {
                    if absent_ok {
                        eprintln!("absent {url}");
                        return Ok(());
                    }
                    return Err(format!("{url}: fetch returned void"));
                };
                let expected = format!("{} {}", month_name_upper(month)?, year);
                (body, url, Some(expected))
            };
            let text = std::str::from_utf8(&raw)
                .map_err(|_| format!("{origin}: Culgoora body is not UTF-8"))?;
            if let Some(expected) = expected_header {
                let header = text.lines().next().unwrap_or("").trim_end_matches('\r');
                if !header.contains(&expected) {
                    return Err(format!(
                        "{origin}: header {header:?} does not name {expected:?}"
                    ));
                }
            }
            let (records, fragments) = parse_culgoora_text(text)?;
            if records.is_empty() {
                return Err(format!(
                    "{origin}: no Culgoora event rows ({fragments} fragments) — the asset stays unwritten"
                ));
            }
            let bytes = write_cul_bin(&records)?;
            parse_cul_bin(&bytes)?;
            write_asset(&out, &bytes, ci_mode)?;
            eprintln!(
                "{out}: Culgoora {} event rows ({} B), {} fragment rows, unix {:.0}..{:.0}, sha256 {}",
                records.len(),
                bytes.len(),
                fragments,
                records[0].t_start,
                records[records.len() - 1].t_start,
                sha256_hex(&bytes)
            );
            eprintln!("origin {origin}");
        }
        other => return Err(format!("--product {other} is not srs, apl or culgoora")),
    }
    Ok(())
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(msg) = run(&args) {
        eprintln!("swpc_radio_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_srs_record() -> Vec<u8> {
        let mut rec = vec![0u8; SRS_RECORD_BYTES];
        let header = [
            13u8, 1, 1, 6, 15, 21, 4, 2, 0, 25, 0, 75, 1, 145, 20, 0, 0, 75, 0, 180, 1, 145, 20, 0,
        ];
        rec[..SRS_HEADER_BYTES].copy_from_slice(&header);
        for (i, b) in rec[SRS_HEADER_BYTES..].iter_mut().enumerate() {
            *b = (i % 256) as u8;
        }
        rec
    }

    #[test]
    fn srs_url_names_the_san_vito_day_file() {
        assert_eq!(
            srs_url("san-vito", 2013, 1, 1).unwrap(),
            "https://www.ngdc.noaa.gov/stp/space-weather/solar-data/solar-features/solar-radio/rstn-spectral/san-vito/2013/01/sv130101.srs.gz"
        );
        assert_eq!(
            srs_url("learmonth", 2015, 1, 1).unwrap(),
            "https://www.ngdc.noaa.gov/stp/space-weather/solar-data/solar-features/solar-radio/rstn-spectral/learmonth/2015/01/lm150101.srs.gz"
        );
    }

    #[test]
    fn srs_record_reads_big_endian_band_header_and_roundtrips() {
        let raw = synthetic_srs_record();
        let records = parse_srs(&raw).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(be_u16(&records[0].raw, 8), 25);
        assert_eq!(be_u16(&records[0].raw, 20), 401);
        assert_eq!(srs_record_time(&records[0].raw).unwrap(), 1_357_020_921.0);
        let bytes = write_srs_bin(&records);
        assert_eq!(bytes.len(), 8 + SRS_RECORD_BYTES);
        assert_eq!(parse_srs_bin(&bytes).unwrap(), records);
        assert!(parse_srs(&raw[..SRS_RECORD_BYTES - 1]).is_err());
    }

    #[test]
    fn apl_line_keeps_a_blank_channel_absent_and_roundtrips() {
        let line = "APLM20150101000000     18     39     57    107    134           299    518\n";
        let records = parse_apl_text(line).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(&records[0].station, b"APLM");
        assert_eq!(records[0].values[0], Some(18.0));
        assert_eq!(records[0].values[5], None);
        let bytes = write_apl_bin(&records);
        assert_eq!(parse_apl_bin(&bytes).unwrap(), records);
    }

    #[test]
    fn apl_url_follows_the_day_month_year_name() {
        assert_eq!(
            apl_url("learmonth", 2015, 1, 1).unwrap(),
            "https://www.ngdc.noaa.gov/stp/space-weather/solar-data/solar-features/solar-radio/rstn-1-second/learmonth/2015/01/01jan15.apl.gz"
        );
    }

    #[test]
    fn culgoora_line_reads_times_type_frequency_and_note() {
        let text = "CULGOORA RADIOSPECTROGRAPH OBSERVATIONS JANUARY 2014\n\
140101  0000 0800   CULG   0037.0    0328.0      III    N             1       18     180   \n\
140108              CULG   0349.0    0402.0    II       SH            1       50     180   FLA ESS 600\n\
140114  0000 0800   CULG\n";
        let (records, fragments) = parse_culgoora_text(text).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(fragments, 1);
        assert_eq!(records[0].event_type, "III");
        assert_eq!(records[0].code.as_deref(), Some("N"));
        assert_eq!(records[0].window_start_min, Some(0));
        assert_eq!(records[0].window_end_min, Some(480));
        assert_eq!(records[0].freq_low_mhz, Some(18.0));
        assert_eq!(records[0].freq_high_mhz, Some(180.0));
        assert_eq!(records[1].event_type, "II");
        assert_eq!(records[1].note.as_deref(), Some("FLA ESS 600"));
        let bytes = write_cul_bin(&records).unwrap();
        assert_eq!(parse_cul_bin(&bytes).unwrap(), records);
    }

    #[test]
    fn culgoora_url_names_the_monthly_report() {
        assert_eq!(
            culgoora_url(2014, 1).unwrap(),
            "https://www.ngdc.noaa.gov/stp/space-weather/solar-data/solar-features/solar-radio/radio-bursts/reports/culgoora/solar-radio_culgoora_201401.txt"
        );
    }
}
