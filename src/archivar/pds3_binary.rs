use crate::archivar::pds3_table::odl_kv;

pub const PACK_HEADER: &str = "P3BN-TSV";

#[derive(Clone, Debug, PartialEq)]
pub struct BinColumn {
    pub name: String,
    pub unit: Option<String>,
    pub data_type: Option<String>,
    pub missing_constant: Option<f64>,
    pub start_byte: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BinRow {
    pub values: Vec<Option<f64>>,
    pub arrays: Vec<Vec<u8>>,
}

fn numeric_type(up: &str) -> bool {
    matches!(
        up,
        "MSB_INTEGER"
            | "SUN_INTEGER"
            | "SIGNED_INTEGER"
            | "LSB_INTEGER"
            | "INTEL_INTEGER"
            | "MSB_UNSIGNED_INTEGER"
            | "SUN_UNSIGNED_INTEGER"
            | "LSB_UNSIGNED_INTEGER"
            | "INTEL_UNSIGNED_INTEGER"
            | "IEEE_REAL"
            | "MSB_REAL"
            | "LSB_REAL"
            | "PC_REAL"
    )
}

pub fn is_array_column(c: &BinColumn) -> bool {
    let Some(data_type) = c.data_type.as_deref() else {
        return false;
    };
    numeric_type(&data_type.to_ascii_uppercase()) && !matches!(c.bytes, 1 | 2 | 4 | 8)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pds3BinaryTable {
    pub columns: Vec<BinColumn>,
    pub rows: Vec<BinRow>,
}

#[derive(Clone, Debug)]
pub struct BinMeta {
    pub record_type: Option<String>,
    pub record_bytes: Option<usize>,
    pub file_records: Option<usize>,
    pub data_file: Option<String>,
    pub start_time: Option<String>,
    pub stop_time: Option<String>,
    pub spacecraft_name: Option<String>,
    pub target_name: Option<String>,
    pub instrument_name: Option<String>,
    pub product_id: Option<String>,
    pub columns: Vec<BinColumn>,
}

type RowValues = Vec<Option<f64>>;
type DecodeOutput = (Vec<RowValues>, usize, usize);

pub fn parse_label(text: &str) -> Option<BinMeta> {
    let mut meta = BinMeta {
        record_type: None,
        record_bytes: None,
        file_records: None,
        data_file: None,
        start_time: None,
        stop_time: None,
        spacecraft_name: None,
        target_name: None,
        instrument_name: None,
        product_id: None,
        columns: Vec::new(),
    };
    let mut column: Option<BinColumn> = None;
    for (key, value) in odl_kv(text) {
        match key.as_str() {
            "OBJECT" => {
                if value == "COLUMN" {
                    column = Some(BinColumn {
                        name: String::new(),
                        unit: None,
                        data_type: None,
                        missing_constant: None,
                        start_byte: 0,
                        bytes: 0,
                    });
                }
            }
            "NAME" => {
                if let Some(c) = column.as_mut() {
                    c.name = value;
                }
            }
            "UNIT" => {
                if let Some(c) = column.as_mut() {
                    c.unit = Some(value);
                }
            }
            "DATA_TYPE" => {
                if let Some(c) = column.as_mut() {
                    c.data_type = Some(value);
                }
            }
            "START_BYTE" => {
                if let Some(c) = column.as_mut()
                    && let Ok(v) = value.parse()
                {
                    c.start_byte = v;
                }
            }
            "BYTES" => {
                if let Some(c) = column.as_mut()
                    && let Ok(v) = value.parse()
                {
                    c.bytes = v;
                }
            }
            "MISSING_CONSTANT" => {
                if let Some(c) = column.as_mut() {
                    c.missing_constant = value.parse::<f64>().ok().filter(|x| x.is_finite());
                }
            }
            "END_OBJECT" => {
                if value == "COLUMN"
                    && let Some(c) = column.take()
                    && c.start_byte > 0
                    && c.bytes > 0
                {
                    meta.columns.push(c);
                }
            }
            "RECORD_TYPE" => meta.record_type = Some(value),
            "RECORD_BYTES" => meta.record_bytes = value.parse().ok(),
            "FILE_RECORDS" => meta.file_records = value.parse().ok(),
            "^TABLE" | "^DATA_SET" => meta.data_file = Some(value),
            "START_TIME" => meta.start_time = Some(value),
            "STOP_TIME" => meta.stop_time = Some(value),
            "SPACECRAFT_NAME" => meta.spacecraft_name = Some(value),
            "TARGET_NAME" => meta.target_name = Some(value),
            "INSTRUMENT_NAME" => meta.instrument_name = Some(value),
            "PRODUCT_ID" => meta.product_id = Some(value),
            _ => {}
        }
    }
    meta.columns.sort_by_key(|c| c.start_byte);
    Some(meta)
}

fn int_of(raw: &[u8], big_endian: bool, signed: bool) -> Option<f64> {
    let be = |b: [u8; 2]| {
        if big_endian {
            i16::from_be_bytes(b)
        } else {
            i16::from_le_bytes(b)
        }
    };
    let be4 = |b: [u8; 4]| {
        if big_endian {
            i32::from_be_bytes(b)
        } else {
            i32::from_le_bytes(b)
        }
    };
    let be8 = |b: [u8; 8]| {
        if big_endian {
            i64::from_be_bytes(b)
        } else {
            i64::from_le_bytes(b)
        }
    };
    let ue = |b: [u8; 2]| {
        if big_endian {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        }
    };
    let ue4 = |b: [u8; 4]| {
        if big_endian {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        }
    };
    let ue8 = |b: [u8; 8]| {
        if big_endian {
            u64::from_be_bytes(b)
        } else {
            u64::from_le_bytes(b)
        }
    };
    let v = match raw.len() {
        1 => {
            if signed {
                raw[0] as i8 as f64
            } else {
                raw[0] as f64
            }
        }
        2 => {
            let b = [raw[0], raw[1]];
            if signed { be(b) as f64 } else { ue(b) as f64 }
        }
        4 => {
            let b = [raw[0], raw[1], raw[2], raw[3]];
            if signed { be4(b) as f64 } else { ue4(b) as f64 }
        }
        8 => {
            let b = [
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ];
            if signed { be8(b) as f64 } else { ue8(b) as f64 }
        }
        _ => return None,
    };
    Some(v)
}

pub fn real_of(raw: &[u8], big_endian: bool) -> Option<f64> {
    let v = match raw.len() {
        4 => {
            let b = [raw[0], raw[1], raw[2], raw[3]];
            if big_endian {
                f32::from_be_bytes(b) as f64
            } else {
                f32::from_le_bytes(b) as f64
            }
        }
        8 => {
            let b = [
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ];
            if big_endian {
                f64::from_be_bytes(b)
            } else {
                f64::from_le_bytes(b)
            }
        }
        _ => return None,
    };
    if v.is_finite() { Some(v) } else { None }
}

fn decode_binary_cell(field: &[u8], data_type: &str, missing: Option<f64>) -> Option<f64> {
    let up = data_type.to_ascii_uppercase();
    if up == "TIME" || up.starts_with("ASCII") {
        return crate::archivar::pds3_table::parse_cell(field, &up, missing);
    }
    let raw = match up.as_str() {
        "MSB_INTEGER" | "SUN_INTEGER" | "SIGNED_INTEGER" => int_of(field, true, true),
        "LSB_INTEGER" | "INTEL_INTEGER" => int_of(field, false, true),
        "MSB_UNSIGNED_INTEGER" | "SUN_UNSIGNED_INTEGER" => int_of(field, true, false),
        "LSB_UNSIGNED_INTEGER" | "INTEL_UNSIGNED_INTEGER" => int_of(field, false, false),
        "IEEE_REAL" | "MSB_REAL" => real_of(field, true),
        "LSB_REAL" | "PC_REAL" => real_of(field, false),
        "INTEGER"
        | "UNSIGNED_INTEGER"
        | "REAL"
        | "FLOAT"
        | "PC_INTEGER"
        | "PC_UNSIGNED_INTEGER"
        | "VAX_INTEGER"
        | "VAX_REAL" => return None,
        _ => return None,
    };
    match raw {
        Some(v) if !v.is_finite() => None,
        Some(v) => match missing {
            Some(m) if v == m => None,
            _ => Some(v),
        },
        None => None,
    }
}

pub fn decode_rows(bytes: &[u8], meta: &BinMeta) -> Option<DecodeOutput> {
    if meta
        .record_type
        .as_deref()
        .is_some_and(|r| !r.eq_ignore_ascii_case("FIXED_LENGTH"))
    {
        return None;
    }
    let stride = meta.record_bytes?;
    if stride == 0 {
        return None;
    }
    let complete = bytes.len() / stride;
    let trailing = bytes.len() - complete * stride;
    if complete == 0 {
        return None;
    }
    let mut rows = Vec::with_capacity(complete);
    let mut skipped = 0usize;
    for i in 0..complete {
        let at = i * stride;
        let rec = bytes.get(at..at + stride)?;
        let mut vals = Vec::with_capacity(meta.columns.len());
        for c in &meta.columns {
            let from = c.start_byte.checked_sub(1)?;
            let v = match (rec.get(from..from + c.bytes), c.data_type.as_deref()) {
                (Some(field), Some(data_type)) => {
                    decode_binary_cell(field, data_type, c.missing_constant)
                }
                _ => None,
            };
            vals.push(v);
        }
        if vals.iter().all(|v| v.is_none()) {
            skipped += 1;
        }
        rows.push(vals);
    }
    Some((rows, skipped, trailing))
}

fn hex_of(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

fn byte_of_hex(hi: u8, lo: u8) -> Option<u8> {
    let v = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    Some((v(hi)? << 4) | v(lo)?)
}

fn bytes_of_hex(text: &str) -> Option<Vec<u8>> {
    let raw = text.as_bytes();
    if !raw.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(raw.len() / 2);
    for pair in raw.as_chunks::<2>().0 {
        out.push(byte_of_hex(pair[0], pair[1])?);
    }
    Some(out)
}

fn safe_field(text: &str) -> bool {
    !text.contains('\t') && !text.contains('\n') && !text.contains('\r')
}

pub fn pack(table: &Pds3BinaryTable) -> Option<String> {
    if table.columns.is_empty() {
        return None;
    }
    for c in &table.columns {
        if !safe_field(&c.name) {
            return None;
        }
        if let Some(u) = &c.unit
            && !safe_field(u)
        {
            return None;
        }
        if let Some(t) = &c.data_type
            && !safe_field(t)
        {
            return None;
        }
        if c.missing_constant.is_some_and(|v| !v.is_finite()) {
            return None;
        }
    }
    let mut out = String::from(PACK_HEADER);
    out.push('\n');
    for c in &table.columns {
        out.push_str(&format!(
            "C\t{}\t{}\t{}\t{}\t{}\t{}\n",
            c.name,
            c.unit.as_deref().unwrap_or(""),
            c.data_type.as_deref().unwrap_or(""),
            match c.missing_constant {
                Some(v) => format!("{v}"),
                None => String::new(),
            },
            c.start_byte,
            c.bytes
        ));
    }
    let n = table.columns.len();
    for row in &table.rows {
        if row.values.len() != n || row.arrays.len() != n {
            return None;
        }
        out.push('R');
        for v in &row.values {
            out.push('\t');
            if let Some(x) = v {
                if !x.is_finite() {
                    return None;
                }
                out.push_str(&format!("{x}"));
            }
        }
        for a in &row.arrays {
            out.push('\t');
            out.push_str(&hex_of(a));
        }
        out.push('\n');
    }
    Some(out)
}

pub fn parse_table(bytes: &[u8]) -> Option<Pds3BinaryTable> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != PACK_HEADER {
        return None;
    }
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        match cols.first() {
            Some(&"C") => {
                if cols.len() != 7 {
                    return None;
                }
                let unit = if cols[2].is_empty() {
                    None
                } else {
                    Some(cols[2].to_string())
                };
                let data_type = if cols[3].is_empty() {
                    None
                } else {
                    Some(cols[3].to_string())
                };
                let missing_constant = if cols[4].is_empty() {
                    None
                } else {
                    let v = cols[4].parse::<f64>().ok()?;
                    if !v.is_finite() {
                        return None;
                    }
                    Some(v)
                };
                columns.push(BinColumn {
                    name: cols[1].to_string(),
                    unit,
                    data_type,
                    missing_constant,
                    start_byte: cols[5].parse::<usize>().ok()?,
                    bytes: cols[6].parse::<usize>().ok()?,
                });
            }
            Some(&"R") => rows.push(line),
            _ => return None,
        }
    }
    if columns.is_empty() {
        return None;
    }
    let n = columns.len();
    let mut out_rows = Vec::with_capacity(rows.len());
    for line in rows {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 1 + 2 * n {
            return None;
        }
        let mut values = Vec::with_capacity(n);
        for cell in &cols[1..1 + n] {
            if cell.is_empty() {
                values.push(None);
                continue;
            }
            let v = cell.parse::<f64>().ok()?;
            if !v.is_finite() {
                return None;
            }
            values.push(Some(v));
        }
        let mut arrays = Vec::with_capacity(n);
        for cell in &cols[1 + n..] {
            arrays.push(bytes_of_hex(cell)?);
        }
        out_rows.push(BinRow { values, arrays });
    }
    Some(Pds3BinaryTable {
        columns,
        rows: out_rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LRS_LABEL: &str = "PDS_VERSION_ID = PDS3
RECORD_TYPE = FIXED_LENGTH
RECORD_BYTES = 12
FILE_RECORDS = 2
^DATA_SET = \"LRS_RAW.DAT\"
SPACECRAFT_NAME = KAGUYA
TARGET_NAME = MOON
INSTRUMENT_NAME = \"LUNAR RADAR SOUNDER\"
START_TIME = 2007-09-14T01:31:01.000Z

OBJECT = TABLE
  COLUMNS = 3
  OBJECT = COLUMN
    NAME = PACKET_TIME
    DATA_TYPE = MSB_INTEGER
    START_BYTE = 1
    BYTES = 4
  END_OBJECT = COLUMN
  OBJECT = COLUMN
    NAME = ECHO_POWER
    DATA_TYPE = MSB_UNSIGNED_INTEGER
    START_BYTE = 5
    BYTES = 4
  END_OBJECT = COLUMN
  OBJECT = COLUMN
    NAME = STATUS
    DATA_TYPE = LSB_INTEGER
    MISSING_CONSTANT = -1
    START_BYTE = 9
    BYTES = 4
  END_OBJECT = COLUMN
END_OBJECT = TABLE
END
";

    fn lrs_records() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&1000i32.to_be_bytes());
        out.extend_from_slice(&42u32.to_be_bytes());
        out.extend_from_slice(&7i32.to_le_bytes());
        out.extend_from_slice(&2000i32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(-1i32).to_le_bytes());
        out
    }

    #[test]
    fn parse_label_reads_the_binary_label() {
        let meta = parse_label(LRS_LABEL).expect("label parses");
        assert_eq!(meta.record_type.as_deref(), Some("FIXED_LENGTH"));
        assert_eq!(meta.record_bytes, Some(12));
        assert_eq!(meta.file_records, Some(2));
        assert_eq!(meta.data_file.as_deref(), Some("LRS_RAW.DAT"));
        assert_eq!(meta.spacecraft_name.as_deref(), Some("KAGUYA"));
        assert_eq!(meta.target_name.as_deref(), Some("MOON"));
        assert_eq!(meta.columns.len(), 3);
        assert_eq!(meta.columns[0].name, "PACKET_TIME");
        assert_eq!(meta.columns[0].data_type.as_deref(), Some("MSB_INTEGER"));
        assert_eq!(meta.columns[0].start_byte, 1);
        assert_eq!(meta.columns[0].bytes, 4);
        assert_eq!(
            meta.columns[1].data_type.as_deref(),
            Some("MSB_UNSIGNED_INTEGER")
        );
        assert_eq!(meta.columns[2].missing_constant, Some(-1.0));
    }

    #[test]
    fn decode_reads_binary_records_and_skips_the_missing_constant() {
        let meta = parse_label(LRS_LABEL).expect("label parses");
        let bytes = lrs_records();
        let (rows, skipped, trailing) = decode_rows(&bytes, &meta).expect("rows");
        assert_eq!(rows.len(), 2);
        assert_eq!(skipped, 0);
        assert_eq!(trailing, 0);
        assert_eq!(rows[0][0], Some(1000.0));
        assert_eq!(rows[0][1], Some(42.0));
        assert_eq!(rows[0][2], Some(7.0));
        assert_eq!(rows[1][0], Some(2000.0));
        assert_eq!(rows[1][1], Some(0.0));
        assert_eq!(rows[1][2], None);
    }

    #[test]
    fn decode_rejects_non_fixed_length_and_missing_record_bytes() {
        let mut meta = parse_label(LRS_LABEL).expect("label parses");
        meta.record_type = Some("STREAM".to_string());
        assert!(decode_rows(&lrs_records(), &meta).is_none());
        let mut meta = parse_label(LRS_LABEL).expect("label parses");
        meta.record_bytes = None;
        assert!(decode_rows(&lrs_records(), &meta).is_none());
    }

    #[test]
    fn decode_binary_cell_never_emits_a_fabricated_zero() {
        assert_eq!(
            decode_binary_cell(&[0xFF, 0xFE], "MSB_INTEGER", None),
            Some(-2.0)
        );
        assert_eq!(
            decode_binary_cell(&[0xFF, 0xFE], "LSB_INTEGER", None),
            Some(-257.0)
        );
        assert_eq!(
            decode_binary_cell(&[0xFF, 0xFE], "MSB_UNSIGNED_INTEGER", None),
            Some(65534.0)
        );
        assert_eq!(
            decode_binary_cell(&[0xFF, 0xFE], "LSB_UNSIGNED_INTEGER", None),
            Some(65279.0)
        );
        assert_eq!(decode_binary_cell(&[0x00, 0x00], "IEEE_REAL", None), None);
        assert_eq!(decode_binary_cell(&[0x00, 0x00], "VAX_REAL", None), None);
        assert_eq!(
            decode_binary_cell(&[0x3F, 0x80, 0x00, 0x00], "IEEE_REAL", None),
            Some(1.0)
        );
        assert_eq!(
            decode_binary_cell(&[0x00, 0x00, 0x80, 0x3F], "PC_REAL", None),
            Some(1.0)
        );
        assert_eq!(
            decode_binary_cell(&[0x7F, 0x80, 0x00, 0x00], "IEEE_REAL", None),
            None
        );
        assert_eq!(
            decode_binary_cell(&[0x00, 0x00], "UNKNOWN_TYPE", None),
            None
        );
        assert_eq!(
            decode_binary_cell(&[0xFF, 0xFF], "MSB_INTEGER", Some(-1.0)),
            None
        );
        assert_eq!(decode_binary_cell(b"", "MSB_INTEGER", None), None);
    }

    #[test]
    fn pack_and_roundtrip_hold_with_missing_cells() {
        let meta = parse_label(LRS_LABEL).expect("label parses");
        let (rows, _, _) = decode_rows(&lrs_records(), &meta).expect("rows");
        let columns = meta.columns.clone();
        let n = columns.len();
        let table = Pds3BinaryTable {
            columns,
            rows: rows
                .into_iter()
                .map(|values| BinRow {
                    values,
                    arrays: vec![Vec::new(); n],
                })
                .collect(),
        };
        let text = pack(&table).expect("packed table writes");
        let parsed = parse_table(text.as_bytes()).expect("packed table parses");
        assert_eq!(parsed, table);
    }

    #[test]
    fn parse_table_rejects_foreign_text() {
        assert!(parse_table(b"").is_none());
        assert!(parse_table(b"XXXX").is_none());
        assert!(parse_table(b"P3FW000000000000").is_none());
    }

    #[test]
    fn pack_and_parse_roundtrip_an_array_column() {
        let columns = vec![
            BinColumn {
                name: "S".to_string(),
                unit: None,
                data_type: Some("MSB_INTEGER".to_string()),
                missing_constant: None,
                start_byte: 1,
                bytes: 4,
            },
            BinColumn {
                name: "WAVEFORM".to_string(),
                unit: Some("digit".to_string()),
                data_type: Some("MSB_UNSIGNED_INTEGER".to_string()),
                missing_constant: None,
                start_byte: 5,
                bytes: 4096,
            },
        ];
        let raw: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        let table = Pds3BinaryTable {
            columns,
            rows: vec![BinRow {
                values: vec![Some(7.0), None],
                arrays: vec![Vec::new(), raw.clone()],
            }],
        };
        let text = pack(&table).expect("tsv writes");
        let parsed = parse_table(text.as_bytes()).expect("tsv parses");
        assert_eq!(parsed, table);
        assert_eq!(parsed.rows[0].arrays[1], raw);
    }
}
