use crate::archivar::hapi_csv::parse_iso_seconds;

pub const FIELDS: usize = 9;
pub const COMPONENT_COUNT: usize = 8;

pub const COMPONENTS: [(u32, &str, &str); COMPONENT_COUNT] = [
    (0, "emtf_zxx_re", "ohm"),
    (1, "emtf_zxx_im", "ohm"),
    (2, "emtf_zxy_re", "ohm"),
    (3, "emtf_zxy_im", "ohm"),
    (4, "emtf_zyx_re", "ohm"),
    (5, "emtf_zyx_im", "ohm"),
    (6, "emtf_zyy_re", "ohm"),
    (7, "emtf_zyy_im", "ohm"),
];

const Z_MT_TO_SI: f64 = 4.0 * std::f64::consts::PI * 1e-4;

#[derive(Clone, Debug, PartialEq)]
pub struct EmtfBin {
    pub epoch_unix: f64,
    pub rows: Vec<[f64; FIELDS]>,
}

fn field_value(text: &str) -> Option<f64> {
    let v: f64 = text.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

fn complex_value(text: &str) -> Option<(f64, f64)> {
    let mut it = text.split_whitespace();
    let re = field_value(it.next()?)?;
    let im = field_value(it.next()?)?;
    Some((re, im))
}

fn attr_value(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}

fn element<'a>(scope: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = scope.find(open)?;
    let after = &scope[start..];
    let end = after.find(close)?;
    Some(&after[..end])
}

fn tagged_complex(scope: &str, name: &str) -> Option<(f64, f64)> {
    let needle = format!("name=\"{name}\"");
    let at = scope.find(&needle)?;
    let rest = &scope[at..];
    let gt = rest.find('>')?;
    let text = &rest[gt + 1..];
    let lt = text.find('<')?;
    complex_value(&text[..lt])
}

fn period_blocks(body: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("<Period") {
        let after = &rest[start..];
        let Some(end) = after.find("</Period>") else {
            break;
        };
        blocks.push(&after[..end]);
        rest = &after[end + "</Period>".len()..];
    }
    blocks
}

fn parse_epoch(body: &str) -> Option<f64> {
    let start = body.find("<Start>")? + "<Start>".len();
    let end = body[start..].find("</Start>")? + start;
    parse_iso_seconds(body[start..end].trim())
}

fn parse_rows(body: &str) -> Vec<[f64; FIELDS]> {
    let mut records = Vec::new();
    for block in period_blocks(body) {
        let Some(period) = attr_value(block, "value").and_then(|v| field_value(&v)) else {
            continue;
        };
        if !(period > 0.0) {
            continue;
        }
        let Some(z) = element(block, "<Z ", "</Z>") else {
            continue;
        };
        let (Some(zxx), Some(zxy), Some(zyx), Some(zyy)) = (
            tagged_complex(z, "Zxx"),
            tagged_complex(z, "Zxy"),
            tagged_complex(z, "Zyx"),
            tagged_complex(z, "Zyy"),
        ) else {
            continue;
        };
        records.push([
            period,
            zxx.0 * Z_MT_TO_SI,
            zxx.1 * Z_MT_TO_SI,
            zxy.0 * Z_MT_TO_SI,
            zxy.1 * Z_MT_TO_SI,
            zyx.0 * Z_MT_TO_SI,
            zyx.1 * Z_MT_TO_SI,
            zyy.0 * Z_MT_TO_SI,
            zyy.1 * Z_MT_TO_SI,
        ]);
    }
    records
}

pub fn parse_xml(bytes: &[u8]) -> Option<EmtfBin> {
    let body = std::str::from_utf8(bytes).ok()?;
    let epoch_unix = parse_epoch(body)?;
    let mut rows = parse_rows(body);
    rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
    if rows.is_empty() {
        None
    } else {
        Some(EmtfBin { epoch_unix, rows })
    }
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    COMPONENTS.iter().find(|c| c.0 == comp).map(|c| c.1)
}

pub fn component_bins(bin: &EmtfBin, comp: usize) -> Vec<(f64, f64, f64)> {
    if comp >= COMPONENT_COUNT {
        return Vec::new();
    }
    let mut points: Vec<(f64, f64)> = Vec::new();
    for row in &bin.rows {
        let period = row[0];
        let value = row[1 + comp];
        if !period.is_finite() || !value.is_finite() || period <= 0.0 {
            continue;
        }
        let freq = 1.0 / period;
        if !freq.is_finite() || freq <= 0.0 {
            continue;
        }
        points.push((freq, value));
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let freqs: Vec<f64> = points.iter().map(|p| p.0).collect();
    let mut out = Vec::with_capacity(points.len());
    for (i, &(freq, value)) in points.iter().enumerate() {
        let prev = if i > 0 {
            freqs.get(i - 1).copied()
        } else {
            None
        };
        let next = freqs.get(i + 1).copied();
        let bin_width = match (prev, next) {
            (Some(lo), Some(hi)) => (hi - lo) * 0.5,
            (Some(lo), None) => (freq - lo).abs(),
            (None, Some(hi)) => (hi - freq).abs(),
            (None, None) => 0.0,
        };
        out.push((freq, bin_width, value));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<EM_TF>
  <Site><Start>2010-06-02T02:01:32</Start><End>2010-06-30T16:44:38</End></Site>
  <Data count="2">
    <Period value="10.0" units="secs">
      <Z type="complex" size="2  2" units="[mV/km]/[nT]">
        <value name="Zxx" output="Ex" input="Hx">1.0 2.0</value>
        <value name="Zxy" output="Ex" input="Hy">3.0 4.0</value>
        <value name="Zyx" output="Ey" input="Hx">5.0 6.0</value>
        <value name="Zyy" output="Ey" input="Hy">7.0 8.0</value>
      </Z>
    </Period>
    <Period value="20.0" units="secs">
      <Z type="complex" size="2  2">
        <value name="Zxx" output="Ex" input="Hx">9.0 10.0</value>
        <value name="Zxy" output="Ex" input="Hy">11.0 12.0</value>
        <value name="Zyx" output="Ey" input="Hx">13.0 14.0</value>
      </Z>
    </Period>
  </Data>
</EM_TF>"#;

    fn row(period: f64, zxx_re: f64) -> [f64; FIELDS] {
        [period, zxx_re, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
    }

    #[test]
    fn raw_xml_parses_complete_period_and_skips_the_incomplete() {
        let bin = parse_xml(SAMPLE.as_bytes()).expect("raw XML parses");
        assert_eq!(bin.epoch_unix, 1_275_444_092.0);
        assert_eq!(bin.rows.len(), 1);
        let c = Z_MT_TO_SI;
        assert_eq!(
            bin.rows[0],
            [
                10.0,
                c,
                2.0 * c,
                3.0 * c,
                4.0 * c,
                5.0 * c,
                6.0 * c,
                7.0 * c,
                8.0 * c
            ]
        );
    }

    #[test]
    fn foreign_xml_is_void() {
        assert!(parse_xml(b"XXXX").is_none());
        assert!(parse_xml(b"<EM_TF></EM_TF>").is_none());
    }

    #[test]
    fn component_name_maps_the_read_site() {
        assert_eq!(component_name(0), Some("emtf_zxx_re"));
        assert_eq!(component_name(7), Some("emtf_zyy_im"));
        assert_eq!(component_name(8), None);
    }

    #[test]
    fn component_bins_convert_period_to_freq_and_compute_widths() {
        let bin = EmtfBin {
            epoch_unix: 1.0,
            rows: vec![row(10.0, 1.0), row(20.0, 2.0), row(40.0, 3.0)],
        };
        let bins = component_bins(&bin, 0);
        assert_eq!(bins.len(), 3);
        assert!((bins[0].0 - 0.025).abs() < 1e-12);
        assert!((bins[0].1 - 0.025).abs() < 1e-12);
        assert_eq!(bins[0].2, 3.0);
        assert!((bins[1].0 - 0.05).abs() < 1e-12);
        assert!((bins[1].1 - 0.0375).abs() < 1e-12);
        assert_eq!(bins[1].2, 2.0);
        assert!((bins[2].0 - 0.1).abs() < 1e-12);
        assert!((bins[2].1 - 0.05).abs() < 1e-12);
        assert_eq!(bins[2].2, 1.0);
    }
}
