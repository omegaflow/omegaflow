#[derive(Clone)]
pub struct MediumParams {
    pub sound_speed_m_s: Option<f64>,
    pub p_wave_m_s: Option<f64>,
    pub s_wave_m_s: Option<f64>,
    pub thermal_diffusivity_m2_s: Option<f64>,
    pub molecular_diffusivity_m2_s: Option<f64>,
}

impl MediumParams {
    pub fn wire(&self) -> Option<[f64; 5]> {
        Some([
            self.sound_speed_m_s?,
            self.p_wave_m_s?,
            self.s_wave_m_s?,
            self.thermal_diffusivity_m2_s?,
            self.molecular_diffusivity_m2_s?,
        ])
    }
}

static MEDIA_PARAMS: &str = include_str!("media_params.tsv");

fn parse_slot(token: &str) -> Option<f64> {
    if token == "-" || token.eq_ignore_ascii_case("absent") {
        return None;
    }
    let v = token.parse::<f64>().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

pub fn medium_params_of(body_name: &str) -> Option<MediumParams> {
    for line in MEDIA_PARAMS.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let Some(name) = it.next() else {
            continue;
        };
        if name != body_name {
            continue;
        }
        let vals: Vec<Option<f64>> = it.map(parse_slot).collect();
        if vals.len() != 5 {
            return None;
        }
        return Some(MediumParams {
            sound_speed_m_s: vals[0],
            p_wave_m_s: vals[1],
            s_wave_m_s: vals[2],
            thermal_diffusivity_m2_s: vals[3],
            molecular_diffusivity_m2_s: vals[4],
        });
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_every_data_row_parses() {
        for line in super::MEDIA_PARAMS.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut it = line.split_whitespace();
            let name = it.next().expect("a body name");
            let expected: Vec<Option<f64>> = it.map(super::parse_slot).collect();
            let params = super::medium_params_of(name).expect("row present");
            assert_eq!(
                vec![
                    params.sound_speed_m_s,
                    params.p_wave_m_s,
                    params.s_wave_m_s,
                    params.thermal_diffusivity_m2_s,
                    params.molecular_diffusivity_m2_s,
                ],
                expected
            );
        }
    }

    #[test]
    fn test_probe_absent() {
        assert!(super::medium_params_of("iss").is_none());
        assert!(super::medium_params_of("voyager1").is_none());
    }

    #[test]
    fn test_wire_is_present_only_when_all_five_are_measured() {
        let mars = super::medium_params_of("mars").expect("mars row");
        assert_eq!(mars.s_wave_m_s, Some(3200.0));
        assert_eq!(
            mars.wire(),
            None,
            "one measured field does not make a five-field wire"
        );
        let full = super::MediumParams {
            sound_speed_m_s: Some(340.2),
            p_wave_m_s: Some(5950.0),
            s_wave_m_s: Some(3630.0),
            thermal_diffusivity_m2_s: Some(2.18e-5),
            molecular_diffusivity_m2_s: Some(2.00e-5),
        };
        assert_eq!(full.wire(), Some([340.2, 5950.0, 3630.0, 2.18e-5, 2.00e-5]));
        assert_eq!(
            super::parse_slot("0"),
            None,
            "zero is not a measured medium placeholder"
        );
        assert_eq!(super::parse_slot("-"), None);
    }
}
