use super::text_table;

pub const N_CHANNELS: usize = 945;

#[derive(Clone, Debug, PartialEq)]
pub struct EbhisSeries {
    pub hpx_index: u64,
    pub glon: f64,
    pub glat: f64,
    pub channels: Vec<Option<f64>>,
}

fn channel_names() -> Vec<String> {
    let mut names = Vec::with_capacity(3 + N_CHANNELS);
    names.push("hpx_index".to_string());
    names.push("glon".to_string());
    names.push("glat".to_string());
    for c in 0..N_CHANNELS {
        names.push(format!("ch{c:03}"));
    }
    names
}

pub fn write_tsv(series: &[EbhisSeries]) -> Option<String> {
    let names = channel_names();
    let mut rows = Vec::with_capacity(series.len());
    for s in series {
        if s.channels.len() != N_CHANNELS
            || !s.glon.is_finite()
            || !s.glat.is_finite()
            || s.channels.iter().flatten().any(|v| !v.is_finite())
        {
            return None;
        }
        let mut row = Vec::with_capacity(3 + N_CHANNELS);
        row.push(Some(s.hpx_index as f64));
        row.push(Some(s.glon));
        row.push(Some(s.glat));
        row.extend(s.channels.iter().copied());
        rows.push(row);
    }
    text_table::write_table(&names, &rows)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<EbhisSeries>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (names, rows) = text_table::parse_table(text)?;
    if names != channel_names() {
        return None;
    }
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        if row.len() != 3 + N_CHANNELS {
            return None;
        }
        let hpx = row[0]?;
        if !hpx.is_finite() || hpx < 0.0 || hpx.fract() != 0.0 {
            return None;
        }
        let glon = row[1]?;
        let glat = row[2]?;
        if !glon.is_finite() || !glat.is_finite() {
            return None;
        }
        out.push(EbhisSeries {
            hpx_index: hpx as u64,
            glon,
            glat,
            channels: row[3..].to_vec(),
        });
    }
    Some(out)
}

pub fn parse_bin(bytes: &[u8]) -> Option<Vec<EbhisSeries>> {
    parse_tsv(bytes)
}

pub fn component_name(comp: u32) -> String {
    format!("ebhis_ch_{comp:03}")
}

pub fn component_value(rec: &EbhisSeries, comp: u32) -> Option<f64> {
    rec.channels.get(comp as usize).copied().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_channels() -> Vec<Option<f64>> {
        (0..N_CHANNELS)
            .map(|c| match c {
                0 => Some(-12.5),
                7 => Some(0.0),
                16 => Some(41.25),
                944 => Some(3.5),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn roundtrip_reads_the_mask_and_channel_values() {
        let series = vec![
            EbhisSeries {
                hpx_index: 1_000_003,
                glon: 122.25,
                glat: 15.5,
                channels: sample_channels(),
            },
            EbhisSeries {
                hpx_index: 1_000_004,
                glon: 122.75,
                glat: 15.0,
                channels: (0..N_CHANNELS).map(|_| None).collect(),
            },
        ];
        let text = write_tsv(&series).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(series));
    }

    #[test]
    fn variable_channel_count_survives_the_roundtrip() {
        let mut channels = vec![None; N_CHANNELS];
        channels[0] = Some(1.0);
        channels[500] = Some(2.0);
        let series = vec![EbhisSeries {
            hpx_index: 7,
            glon: 0.0,
            glat: 0.0,
            channels,
        }];
        let text = write_tsv(&series).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(series));
    }

    #[test]
    fn an_empty_series_roundtrips_to_no_records() {
        let text = write_tsv(&[]).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(Vec::new()));
    }

    #[test]
    fn a_truncated_tsv_is_refused() {
        let series = vec![EbhisSeries {
            hpx_index: 3,
            glon: 1.0,
            glat: 2.0,
            channels: sample_channels(),
        }];
        let text = write_tsv(&series).unwrap();
        assert!(parse_tsv(&text.as_bytes()[..text.len() - 1]).is_none());
    }

    #[test]
    fn a_foreign_header_is_refused() {
        assert!(parse_tsv(b"XXXX").is_none());
    }

    #[test]
    fn component_names_and_values_name_the_channel() {
        assert_eq!(component_name(0), "ebhis_ch_000");
        assert_eq!(component_name(7), "ebhis_ch_007");
        assert_eq!(component_name(944), "ebhis_ch_944");
        let series = EbhisSeries {
            hpx_index: 1,
            glon: 0.0,
            glat: 0.0,
            channels: sample_channels(),
        };
        assert_eq!(component_value(&series, 7), Some(0.0));
        assert_eq!(component_value(&series, 1), None);
        assert_eq!(component_value(&series, N_CHANNELS as u32), None);
    }
}
