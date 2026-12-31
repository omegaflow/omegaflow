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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MediumPhase {
    Fluid,
    Solid,
    Plasma,
}

impl MediumPhase {
    fn parse(token: &str) -> Option<Self> {
        match token {
            "fluid" => Some(Self::Fluid),
            "solid" => Some(Self::Solid),
            "plasma" => Some(Self::Plasma),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct MediumLayer {
    pub body: String,
    pub phase: MediumPhase,
    pub layer: String,
    pub params: MediumParams,
}

static MEDIA_PARAMS: &str = include_str!("media_params.tsv");

fn parse_slot(token: &str) -> Option<f64> {
    if token == "-" || token.eq_ignore_ascii_case("absent") {
        return None;
    }
    let v = token.parse::<f64>().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

fn parse_row(line: &str) -> Option<MediumLayer> {
    let mut it = line.split_whitespace();
    let body = it.next()?.to_string();
    let phase = MediumPhase::parse(it.next()?)?;
    let layer = it.next()?.to_string();
    let vals: Vec<Option<f64>> = it.map(parse_slot).collect();
    if vals.len() != 5 {
        return None;
    }
    Some(MediumLayer {
        body,
        phase,
        layer,
        params: MediumParams {
            sound_speed_m_s: vals[0],
            p_wave_m_s: vals[1],
            s_wave_m_s: vals[2],
            thermal_diffusivity_m2_s: vals[3],
            molecular_diffusivity_m2_s: vals[4],
        },
    })
}

pub fn medium_layers() -> Vec<MediumLayer> {
    MEDIA_PARAMS
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                None
            } else {
                parse_row(line)
            }
        })
        .collect()
}

pub fn medium_params_of(body_name: &str, phase: MediumPhase, layer: &str) -> Option<MediumParams> {
    medium_layers()
        .into_iter()
        .find(|row| row.body == body_name && row.phase == phase && row.layer == layer)
        .map(|row| row.params)
}

pub fn medium_params_for(body_name: &str, phase: MediumPhase) -> Option<MediumParams> {
    medium_layers()
        .into_iter()
        .filter(|row| row.body == body_name && row.phase == phase)
        .find(|row| match phase {
            MediumPhase::Solid => {
                row.params.p_wave_m_s.is_some() || row.params.s_wave_m_s.is_some()
            }
            MediumPhase::Fluid | MediumPhase::Plasma => row.params.sound_speed_m_s.is_some(),
        })
        .map(|row| row.params)
}

pub fn medium_wire_of(body_name: &str) -> Option<[f64; 5]> {
    medium_layers()
        .into_iter()
        .filter(|row| row.body == body_name)
        .find_map(|row| row.params.wire())
}

#[cfg(test)]
mod tests {
    static MEDIA_PROVENANCE: &str = include_str!("media_params_provenance.tsv");

    #[test]
    fn every_active_medium_value_has_provenance() {
        use std::collections::HashMap;

        let fields = [
            "sound_m_s",
            "p_wave_m_s",
            "s_wave_m_s",
            "thermal_diffusivity_m2_s",
            "molecular_diffusivity_m2_s",
        ];
        type ProvenanceKey = (String, String, String, String);
        type ProvenanceRow = (String, String, String);
        let mut provenance: HashMap<ProvenanceKey, ProvenanceRow> = HashMap::new();
        for line in MEDIA_PROVENANCE.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(cols.len(), 7, "provenance row has 7 columns: {line}");
            let status = cols[4];
            assert!(
                matches!(
                    status,
                    "belegt" | "abgeleitet" | "proxy" | "modell" | "LLM-vermittelt"
                ),
                "unknown status {status} in {line}"
            );
            assert!(!cols[5].trim().is_empty(), "missing source in {line}");
            assert!(!cols[6].trim().is_empty(), "missing condition in {line}");
            let key = (
                cols[0].to_string(),
                cols[1].to_string(),
                cols[2].to_string(),
                cols[3].to_string(),
            );
            assert!(
                provenance
                    .insert(
                        key,
                        (status.to_string(), cols[5].to_string(), cols[6].to_string())
                    )
                    .is_none(),
                "duplicate provenance row: {line}"
            );
        }

        let mut active = 0usize;
        for row in super::medium_layers() {
            let phase = match row.phase {
                super::MediumPhase::Fluid => "fluid",
                super::MediumPhase::Solid => "solid",
                super::MediumPhase::Plasma => "plasma",
            };
            let values = [
                row.params.sound_speed_m_s,
                row.params.p_wave_m_s,
                row.params.s_wave_m_s,
                row.params.thermal_diffusivity_m2_s,
                row.params.molecular_diffusivity_m2_s,
            ];
            for (field, value) in fields.iter().zip(values) {
                if value.is_some() {
                    active += 1;
                    let key = (
                        row.body.clone(),
                        phase.to_string(),
                        row.layer.clone(),
                        (*field).to_string(),
                    );
                    assert!(
                        provenance.remove(&key).is_some(),
                        "active value without provenance: {key:?}"
                    );
                }
            }
        }
        assert_eq!(
            active, 103,
            "active medium value count changed unexpectedly"
        );
        assert!(
            provenance.is_empty(),
            "provenance rows without active value: {:?}",
            provenance.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn llm_mediated_medium_values_are_marked() {
        let mut marked: Vec<String> = Vec::new();
        for line in MEDIA_PROVENANCE.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(cols.len(), 7, "provenance row has 7 columns: {line}");
            assert!(
                !cols[5].starts_with("LLM-vermittelt:"),
                "LLM marker belongs in the status column, not the source: {line}"
            );
            if cols[4] == "LLM-vermittelt" {
                marked.push(format!("{}.{}.{}.{}", cols[0], cols[1], cols[2], cols[3]));
            }
        }
        marked.sort();
        assert_eq!(
            marked,
            vec![
                "earth.fluid.air.molecular_diffusivity_m2_s".to_string(),
                "mars.fluid.atmosphere.molecular_diffusivity_m2_s".to_string(),
                "moon.solid.regolith.thermal_diffusivity_m2_s".to_string(),
                "pluto.fluid.atmosphere.sound_m_s".to_string(),
                "triton.fluid.atmosphere.thermal_diffusivity_m2_s".to_string(),
            ],
            "LLM-mediated provenance markers must name exactly the known rows"
        );
    }

    #[test]
    fn test_every_data_row_parses() {
        for line in super::MEDIA_PARAMS.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let row = super::parse_row(line).expect("a complete medium layer row");
            let params =
                super::medium_params_of(&row.body, row.phase, &row.layer).expect("row present");
            assert_eq!(
                vec![
                    params.sound_speed_m_s,
                    params.p_wave_m_s,
                    params.s_wave_m_s,
                    params.thermal_diffusivity_m2_s,
                    params.molecular_diffusivity_m2_s,
                ],
                vec![
                    row.params.sound_speed_m_s,
                    row.params.p_wave_m_s,
                    row.params.s_wave_m_s,
                    row.params.thermal_diffusivity_m2_s,
                    row.params.molecular_diffusivity_m2_s,
                ]
            );
        }
    }

    #[test]
    fn test_layer_keys_are_unique() {
        let rows = super::medium_layers();
        let mut keys: Vec<(String, String)> = rows
            .iter()
            .map(|row| (row.body.clone(), row.layer.clone()))
            .collect();
        keys.sort();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len(), "duplicate body/layer row");
    }

    #[test]
    fn test_probe_absent() {
        assert!(super::medium_params_for("iss", super::MediumPhase::Fluid).is_none());
        assert!(super::medium_params_for("voyager1", super::MediumPhase::Fluid).is_none());
    }

    #[test]
    fn test_earth_air_and_crust_stay_separate() {
        let air = super::medium_params_of("earth", super::MediumPhase::Fluid, "air")
            .expect("earth air row");
        let crust = super::medium_params_of("earth", super::MediumPhase::Solid, "crust")
            .expect("earth crust row");
        assert_eq!(air.sound_speed_m_s, Some(340.4));
        assert_eq!(air.p_wave_m_s, None);
        assert_eq!(air.thermal_diffusivity_m2_s, Some(2.10e-5));
        assert_eq!(crust.p_wave_m_s, Some(5800.0));
        assert_eq!(crust.sound_speed_m_s, None);
        assert_eq!(
            super::medium_wire_of("earth"),
            None,
            "air and crust never combine into one five-field wire"
        );
    }

    #[test]
    fn test_wire_is_present_only_when_all_five_are_measured_in_one_layer() {
        let mars_air = super::medium_params_of("mars", super::MediumPhase::Fluid, "atmosphere")
            .expect("mars atmosphere row");
        assert_eq!(mars_air.sound_speed_m_s, Some(238.0));
        assert_eq!(
            mars_air.wire(),
            None,
            "one layer with partial fields does not make a five-field wire"
        );
        let full = super::MediumParams {
            sound_speed_m_s: Some(340.2),
            p_wave_m_s: Some(340.2),
            s_wave_m_s: Some(340.2),
            thermal_diffusivity_m2_s: Some(2.18e-5),
            molecular_diffusivity_m2_s: Some(2.00e-5),
        };
        assert_eq!(full.wire(), Some([340.2, 340.2, 340.2, 2.18e-5, 2.00e-5]));
        assert_eq!(
            super::parse_slot("0"),
            None,
            "zero is not a measured medium placeholder"
        );
        assert_eq!(super::parse_slot("-"), None);
    }
}
