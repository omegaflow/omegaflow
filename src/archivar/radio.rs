pub const HEADER: &str = "ra_deg\tdec_deg\tplx_mas\tfreq_hz\tbin_width_hz\tflux";

pub const RADIO_FREQ_HZ: f64 = 1.4e9;
pub const RADIO_BIN_WIDTH_HZ: f64 = 42.0e6;

#[derive(Clone, Copy, Debug)]
pub struct RadioSource {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub plx_mas: f64,
    pub freq: f64,
    pub bin_width: f64,
    pub flux: f64,
}

pub fn write_tsv(sources: &[RadioSource]) -> Option<String> {
    let mut out = String::from(HEADER);
    out.push('\n');
    for s in sources {
        if !s.ra_deg.is_finite()
            || !s.dec_deg.is_finite()
            || !s.plx_mas.is_finite()
            || !s.freq.is_finite()
            || !s.bin_width.is_finite()
            || !s.flux.is_finite()
        {
            return None;
        }
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            s.ra_deg, s.dec_deg, s.plx_mas, s.freq, s.bin_width, s.flux
        ));
    }
    Some(out)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Vec<RadioSource>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 6 {
            return None;
        }
        let ra_deg = cols[0].trim().parse::<f64>().ok()?;
        let dec_deg = cols[1].trim().parse::<f64>().ok()?;
        let plx_mas = cols[2].trim().parse::<f64>().ok()?;
        let freq = cols[3].trim().parse::<f64>().ok()?;
        let bin_width = cols[4].trim().parse::<f64>().ok()?;
        let flux = cols[5].trim().parse::<f64>().ok()?;
        if !ra_deg.is_finite()
            || !dec_deg.is_finite()
            || !plx_mas.is_finite()
            || !freq.is_finite()
            || !bin_width.is_finite()
            || !flux.is_finite()
        {
            return None;
        }
        out.push(RadioSource {
            ra_deg,
            dec_deg,
            plx_mas,
            freq,
            bin_width,
            flux,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_roundtrip() {
        let srcs = vec![
            RadioSource {
                ra_deg: 45.04291666666666,
                dec_deg: 0.04002777777777777,
                plx_mas: 0.0,
                freq: RADIO_FREQ_HZ,
                bin_width: RADIO_BIN_WIDTH_HZ,
                flux: 2.7,
            },
            RadioSource {
                ra_deg: 314.95191666666665,
                dec_deg: -0.1424722222222222,
                plx_mas: 0.0,
                freq: RADIO_FREQ_HZ,
                bin_width: RADIO_BIN_WIDTH_HZ,
                flux: 399.2,
            },
        ];
        let text = write_tsv(&srcs).expect("write");
        let parsed = parse_tsv(text.as_bytes()).expect("parse");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].ra_deg, srcs[0].ra_deg);
        assert_eq!(parsed[0].flux, srcs[0].flux);
        assert_eq!(parsed[1].freq, srcs[1].freq);
        assert_eq!(parsed[1].bin_width, srcs[1].bin_width);
    }

    #[test]
    fn radio_rejects_foreign_text() {
        assert!(parse_tsv(b"XXXX00000000").is_none());
    }
}
