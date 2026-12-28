use super::FieldConfig;
use super::tiff::decode_jpeg_raster;

pub struct KeogramColumns {
    pub width: usize,
    pub height: usize,
    pub mean: Vec<f64>,
}

pub fn brightness_columns(jpeg: &[u8]) -> Option<KeogramColumns> {
    let (width, height, pixels) = decode_jpeg_raster(jpeg)?;
    let area = width.checked_mul(height)?;
    if area == 0 || pixels.len() % area != 0 {
        return None;
    }
    let components = pixels.len() / area;
    if components == 0 {
        return None;
    }
    let mut mean = vec![0.0; width];
    for y in 0..height {
        for (x, m) in mean.iter_mut().enumerate() {
            let base = (y * width + x) * components;
            let mut acc = 0.0;
            for c in 0..components {
                acc += pixels[base + c] as f64;
            }
            *m += acc / components as f64;
        }
    }
    for m in mean.iter_mut() {
        *m /= height as f64;
    }
    Some(KeogramColumns {
        width,
        height,
        mean,
    })
}

pub const UNIT: &str = "relative";

pub fn component_name(comp: u32) -> String {
    format!("keogram_col_{comp:04}")
}

pub fn declared_fields(names: &[String], tau: f64) -> Vec<FieldConfig> {
    names
        .iter()
        .enumerate()
        .map(|(comp, _)| {
            let name = component_name(comp as u32);
            FieldConfig {
                key: name.clone(),
                name,
                band_id: None,
                tau,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: UNIT.to_string(),
                freq: crate::archivar::spectral::SPECTRAL_NO_BAND,
                bin_width: crate::archivar::spectral::SPECTRAL_NO_BAND,
                fold: None,
                aperture: crate::archivar::Aperture::None,
            }
        })
        .collect()
}

pub fn parse_csv(bytes: &[u8]) -> Option<Vec<(f64, u32, f64)>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() != 3 {
            return None;
        }
        let (Ok(t_unix), Ok(comp), Ok(mean)) = (
            cells[0].trim().parse::<f64>(),
            cells[1].trim().parse::<u32>(),
            cells[2].trim().parse::<f64>(),
        ) else {
            return None;
        };
        if !t_unix.is_finite() || !mean.is_finite() {
            return None;
        }
        out.push((t_unix, comp, mean));
    }
    Some(out)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let rows = parse_csv(bytes)?;
    if rows.is_empty() {
        None
    } else {
        Some(
            rows.into_iter()
                .map(|(t, comp, mean)| (t, mean, comp))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASELINE_JPEG: &[u8] = &[
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x02, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xff, 0xfe, 0x00, 0x10, 0x4c, 0x61, 0x76, 0x63, 0x36, 0x30,
        0x2e, 0x33, 0x31, 0x2e, 0x31, 0x30, 0x32, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x08, 0x0a,
        0x0a, 0x0b, 0x0a, 0x0b, 0x0d, 0x0d, 0x0d, 0x0d, 0x0d, 0x0d, 0x10, 0x0f, 0x10, 0x10, 0x10,
        0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x12, 0x12, 0x12, 0x15, 0x15, 0x15, 0x12,
        0x12, 0x12, 0x10, 0x10, 0x12, 0x12, 0x14, 0x14, 0x15, 0x15, 0x17, 0x17, 0x17, 0x15, 0x15,
        0x15, 0x15, 0x17, 0x17, 0x19, 0x19, 0x19, 0x1e, 0x1e, 0x1c, 0x1c, 0x23, 0x23, 0x24, 0x2b,
        0x2b, 0x33, 0xff, 0xc4, 0x00, 0x4a, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x10, 0x03, 0x01, 0x12,
        0x00, 0x02, 0x12, 0x00, 0x03, 0x12, 0x00, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02,
        0x11, 0x03, 0x11, 0x00, 0x3f, 0x00, 0x00, 0x00, 0x00, 0xff, 0xd9,
    ];

    #[test]
    fn brightness_columns_of_baseline_jpeg() {
        let cols = brightness_columns(BASELINE_JPEG).expect("baseline jpeg decodes");
        assert_eq!(cols.width, 16);
        assert_eq!(cols.height, 16);
        assert_eq!(cols.mean.len(), 16);
        assert!(cols.mean.iter().all(|m| m.is_finite()));
        assert!(cols.mean.iter().all(|&m| (m - 128.0).abs() < 1.5));
    }

    #[test]
    fn brightness_columns_rejects_invalid_stream() {
        assert!(brightness_columns(&[0x00, 0x01, 0x02, 0x03]).is_none());
    }

    #[test]
    fn raw_csv_keeps_rows() {
        let text = "86400,0,12.5\n86400,1,128\n172800,0,3.25\n";
        let rows = parse_csv(text.as_bytes()).expect("raw CSV parses");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], (86400.0, 1, 128.0));
    }

    #[test]
    fn an_empty_csv_has_no_rows() {
        assert_eq!(parse_csv(b"").expect("empty CSV parses"), Vec::new());
    }

    #[test]
    fn a_non_finite_value_is_void() {
        assert!(parse_csv(b"86400,0,NaN\n").is_none());
    }

    #[test]
    fn a_foreign_csv_is_void() {
        assert!(parse_csv(b"XXXX").is_none());
    }

    #[test]
    fn declared_fields_are_dimensionless_brightness_per_column() {
        let names: Vec<String> = (0..3).map(component_name).collect();
        let fields = declared_fields(&names, 60.0);
        assert_eq!(fields.len(), 3);
        assert!(fields.iter().all(|f| f.unit == UNIT));
        assert_eq!(fields[0].key, "keogram_col_0000");
        assert_eq!(fields[2].key, "keogram_col_0002");
    }
}
