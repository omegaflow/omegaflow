use std::collections::BTreeMap;

use super::*;
use crate::mathematikerin::channel::ChannelDescriptor;

pub trait Radiator: Send + Sync {
    fn accept(&mut self, field: Arc<Buffer>);
}

pub const Φ: f64 = std::f64::consts::GOLDEN_RATIO;
pub const PHI: f64 = Φ;

#[derive(Clone)]
pub enum Motion {
    Surface {
        body_name: String,
        lat: f64,
        lon: f64,
        alt: f64,
    },
    Barycenter {
        body_name: String,
        scale: f64,
    },
    Linear {
        p: [f64; 3],
        v: [f64; 3],
    },
    Kepler {
        rec: Arc<AsteroidRec>,
    },
    Spherical {
        rec: Arc<StarRec>,
    },
}

#[derive(Clone)]
pub enum SampleSource {
    Source(u32),
    Sensor,
    Ephemeris,
}

#[derive(Clone)]
pub struct Sample {
    pub source: SampleSource,
    pub epoch: f64,
    pub ttl: f64,
    pub extent: f64,
    pub tau: f64,
    pub kernel_id: f64,
    pub channel_ref: Option<f64>,
    pub absorption: f64,
    pub advection: f64,
    pub anchor_vmax: f64,
    pub anchor_amax: f64,
    pub anchor_p0: [f64; 3],
    pub motion: Motion,
    pub val: f64,
    pub name: String,
    pub z_flux: f64,
    pub freq: f64,
    pub bin_width: f64,
    pub color_index: f64,
    pub phase: Option<f64>,
}

#[derive(Clone, Debug)]
pub enum Position {
    Source,
    Surface {
        body_name: String,
        lat: f64,
        lon: f64,
        alt: f64,
    },
    SurfaceFlow {
        body_name: String,
        lat: f64,
        lon: f64,
        alt: f64,
        speed: f64,
        track: f64,
        vrate: Option<f64>,
    },
    StateVector {
        p: [f64; 3],
        v: [f64; 3],
        track: bool,
    },
    Barycenter {
        body_name: String,
        scale: f64,
    },
    Electrode {
        system: String,
        units: String,
        x: f64,
        y: f64,
        z: f64,
    },
}

#[derive(Clone, Debug)]
pub struct StationThread {
    pub body_name: String,
    pub lat: f64,
    pub lon: f64,
    pub alt: f64,
}

impl StationThread {
    pub fn motion(&self) -> Motion {
        Motion::Surface {
            body_name: self.body_name.clone(),
            lat: self.lat,
            lon: self.lon,
            alt: self.alt,
        }
    }

    pub fn icrs_at(&self, tdb: f64, eph: &HashMap<String, BodyEphemeris>) -> Option<[f64; 3]> {
        self.motion().at(tdb, tdb, eph)
    }
}

#[derive(Clone)]
pub struct DeclaredBody {
    pub body_name: String,
    pub lat: f64,
    pub lon: f64,
    pub alt: Option<f64>,
    pub receiver_aperture: ReceiverAperture,
}

#[derive(Clone)]
pub struct Channel {
    pub name: String,
    pub value: f64,
    pub position: Position,
    pub epoch: f64,
    pub z: f64,
    pub freq: f64,
    pub bin_width: f64,
    pub station_code: Option<String>,
}

#[derive(Clone)]
pub enum Extract {
    Field(FieldConfig),
    First(FieldConfig, Option<(String, String)>),
    Last(FieldConfig, Option<(String, String)>),
    Count(FieldConfig),
    LastRow(FieldConfig),
    LastObj(String, String, String, String),
    LastLine(String),
    ObjLast(FieldConfig),
    GeojsonEvents {
        mag_key: String,
        min_mag: f64,
        outputs: Vec<String>,
        tau: f64,
        absorption: f64,
        advection: f64,
        mag_type_key: String,
    },
    QuakeMlEvents {
        outputs: Vec<String>,
        tau: f64,
        absorption: f64,
        advection: f64,
    },
    Path(FieldConfig),
    Deep(FieldConfig),
    Regex(FieldConfig),

    Map {
        arr_path: String,
        lat_key: String,
        lon_key: String,
        alt_key: String,
        epoch_key: String,
        val_key: String,
        alt_scale: f64,
        vel_key: String,
        vel_scale: f64,
        trk_key: String,
        vr_key: String,
        fields: Vec<FieldConfig>,
        lat_sign: Option<String>,
        lon_sign: Option<String>,
        epoch_scale: f64,
        tau_key: String,
        mag_type_key: String,
    },
    CelestialMap {
        arr_path: String,
        ra_key: String,
        dec_key: String,
        dist_key: String,
        dist_scale: Option<f64>,
        plx_key: String,
        z_key: String,
        pmra_key: String,
        pmdec_key: String,
        rv_key: String,
        rv_scale: Option<f64>,
        epoch_key: String,
        epoch_mjd: bool,
        fields: Vec<FieldConfig>,
        tau_key: String,
    },
    ProfileMap {
        arr_path: String,
        lat_key: String,
        lon_key: String,
        epoch_key: String,
        pressure_var: String,
        pressure_scale: f64,
        fields: Vec<FieldConfig>,
    },
    EpnCore {
        arr_path: String,
        body_key: String,
        lon_min_key: String,
        lon_max_key: String,
        lat_min_key: String,
        lat_max_key: String,
        alt_min_key: String,
        alt_max_key: String,
        s_region_key: String,
        epoch_key: String,
        epoch_mjd: bool,
        val_key: String,
        fields: Vec<FieldConfig>,
    },
    Volume {
        value_key: String,
        lat_key: String,
        lon_key: String,
        depth_key: String,
        depth_scale: f64,
        name: String,
        frame_body: Option<String>,
    },
    Rows {
        last_line: bool,
        lat_key: String,
        lon_key: String,
        fields: Vec<FieldConfig>,
        tau_key: String,
        epoch_cols: Vec<String>,
        gates: Vec<(String, f64, f64)>,
        bin_s: u64,
        name_prefix: String,
    },
    Flatten {
        arr_path: String,
        geom_path: String,
        epoch_key: String,
        fields: Vec<FieldConfig>,
    },
    CmrPolygon {
        arr_path: String,
        fields: Vec<FieldConfig>,
        epoch_key: String,
        alt_key: String,
        val_key: String,
    },
    CelestialPolygon {
        arr_path: String,
        radius: f64,
        fields: Vec<FieldConfig>,
        epoch_key: String,
        val_key: String,
    },
    KeplerMap {
        arr_path: String,
        a_key: String,
        e_key: String,
        i_key: String,
        om_key: String,
        w_key: String,
        ma_key: String,
        epoch_key: String,
        q_key: String,
        tp_key: String,
        fields: Vec<FieldConfig>,
    },
    Hapi(Vec<(String, String)>),
    Alerce(String),
    XmlCount(String, String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aperture {
    None,
    Flux,
}

impl Aperture {
    pub fn of_class(class: &str) -> Option<Self> {
        match class {
            "none" => Some(Aperture::None),
            "flux" => Some(Aperture::Flux),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct ReceiverAperture {
    slots: [Option<f64>; 18],
}

impl ReceiverAperture {
    pub fn new() -> Self {
        Self { slots: [None; 18] }
    }

    fn index(channel_ref: u8, class: Aperture) -> Option<usize> {
        if (channel_ref as usize) >= 9 {
            return None;
        }
        let c = match class {
            Aperture::None => 0usize,
            Aperture::Flux => 1usize,
        };
        Some(channel_ref as usize * 2 + c)
    }

    pub fn get(&self, channel_ref: u8, class: Aperture) -> Option<f64> {
        Self::index(channel_ref, class).and_then(|i| self.slots[i])
    }

    pub fn set(&mut self, channel_ref: u8, class: Aperture, length: f64) {
        if let Some(i) = Self::index(channel_ref, class) {
            self.slots[i] = Some(length);
        }
    }

    pub fn resolve(&self, channel_ref: u8, class: Aperture) -> Option<f64> {
        self.get(channel_ref, class)
    }

    pub fn for_channel(&self, channel_ref: Option<u8>, class: Aperture) -> Option<f64> {
        channel_ref.and_then(|channel_ref| self.get(channel_ref, class))
    }

    pub fn parse_declaration(spec: &str) -> Self {
        let mut aperture = Self::new();
        for entry in spec.split(',') {
            let mut parts = entry.split(':');
            let Some(force_name) = parts.next() else {
                continue;
            };
            let Some(class_name) = parts.next() else {
                continue;
            };
            let Some(length_spec) = parts.next() else {
                continue;
            };
            let Some(channel_ref) = force_id_of(force_name) else {
                continue;
            };
            let Some(class) = Aperture::of_class(class_name) else {
                continue;
            };
            let Ok(length) = length_spec.parse::<f64>() else {
                continue;
            };
            if length.is_finite() && length > 0.0 {
                aperture.set(channel_ref, class, length);
            }
        }
        aperture
    }
}

impl Default for ReceiverAperture {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TauSource {
    Measured,
    Derived,
    Pending,
}

impl TauSource {
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "measured" => Some(Self::Measured),
            "derived" => Some(Self::Derived),
            "pending" => Some(Self::Pending),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::Derived => "derived",
            Self::Pending => "pending",
        }
    }
}

#[derive(Clone)]
pub struct FieldConfig {
    pub key: String,
    pub name: String,
    pub band_id: Option<String>,
    pub tau: f64,
    pub tau_src: TauSource,
    pub unit: String,
    pub freq: f64,
    pub bin_width: f64,
    pub fold: Option<(u8, String)>,
    pub aperture: Aperture,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediumValue {
    Absent,
    Pending,
    Measured(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediumLine {
    pub absorption: MediumValue,
    pub absorption_unit: Option<String>,
    pub advection: MediumValue,
    pub advection_unit: Option<String>,
}

impl MediumLine {
    pub fn absorption_measured(&self) -> Option<f64> {
        match self.absorption {
            MediumValue::Measured(v) => Some(v),
            _ => None,
        }
    }

    pub fn advection_measured(&self) -> Option<f64> {
        match self.advection {
            MediumValue::Measured(v) => Some(v),
            _ => None,
        }
    }
}

pub const SLOT_ABSENT: f64 = -1.0;

pub const PRESENCE_FLAG_PHASE: f64 = 1.0;
pub const PRESENCE_FLAG_ABSORPTION: f64 = 2.0;
pub const PRESENCE_FLAG_ADVECTION: f64 = 4.0;
pub const PRESENCE_FLAG_FLUX: f64 = 8.0;
pub const PRESENCE_FLAG_QUANTITY: f64 = 16.0;

impl FieldConfig {
    pub fn model_binding(&self) -> (Option<u8>, Option<u8>) {
        field_physics(&self.key)
    }
}

pub fn wire_channel_ref(channel_ref: Option<f64>) -> f64 {
    let Some(channel_ref) = channel_ref else {
        return 0.0;
    };
    channel_ref
}

pub fn field_physics(key: &str) -> (Option<u8>, Option<u8>) {
    static MODEL: std::sync::OnceLock<
        std::collections::HashMap<&'static str, (&'static str, &'static str)>,
    > = std::sync::OnceLock::new();
    let model = MODEL.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        for line in include_str!("../../phi/field_model.tsv").lines() {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() == 3 {
                m.entry(p[0]).or_insert((p[1], p[2]));
            }
        }
        m
    });
    let Some((kernel, force)) = model.get(key) else {
        return (None, None);
    };
    let channel = crate::force::force_id_of(force);
    let kernel = crate::archivar::extract::kernel_id_of(kernel);
    (kernel, channel)
}

pub fn slot_measured(value: f64) -> bool {
    value.is_finite() && value != SLOT_ABSENT
}

pub fn slot_or_pad(value: f64) -> f64 {
    if slot_measured(value) { value } else { 0.0 }
}

pub fn presence_flags(phase: Option<f64>, absorption: f64, advection: f64, z_flux: f64) -> f64 {
    let mut flags = 0.0;
    if phase.is_some() {
        flags += PRESENCE_FLAG_PHASE;
    }
    if slot_measured(absorption) {
        flags += PRESENCE_FLAG_ABSORPTION;
    }
    if slot_measured(advection) {
        flags += PRESENCE_FLAG_ADVECTION;
    }
    if slot_measured(z_flux) {
        flags += PRESENCE_FLAG_FLUX;
    }
    flags
}

pub struct BrowserSensor {
    pub key: String,
    pub channel_ref: u8,
    pub kernel: u8,
    pub ttl: f64,
    pub tau: Option<f64>,
    pub unit: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorKind {
    At,
    On,
    Global,
    Coverage,
    Orbit,
    Query,
    Track,
    Sky,
    Absent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub kind: AnchorKind,
    pub body: Option<String>,
    pub attrs: BTreeMap<String, String>,
    pub legacy: bool,
}

impl Anchor {
    pub fn frame(&self) -> Frame {
        match self.kind {
            AnchorKind::At => self
                .body
                .as_ref()
                .map(|body| Frame::Barycenter {
                    body_name: body.clone(),
                    scale: 1.0,
                })
                .unwrap_or(Frame::Manifest),
            AnchorKind::On => {
                let Some(body) = self.body.as_ref() else {
                    return Frame::Manifest;
                };
                let Some(lat) = self.attrs.get("lat").and_then(|v| v.parse::<f64>().ok()) else {
                    return Frame::Manifest;
                };
                let Some(lon) = self.attrs.get("lon").and_then(|v| v.parse::<f64>().ok()) else {
                    return Frame::Manifest;
                };
                let alt = match self.attrs.get("alt").map(String::as_str) {
                    Some("absent" | "pending") | None => None,
                    Some(v) => v.parse::<f64>().ok(),
                };
                Frame::Surface {
                    body_name: body.clone(),
                    lat,
                    lon,
                    alt,
                }
            }
            _ => Frame::Manifest,
        }
    }
}

#[derive(Clone)]
pub enum Frame {
    Surface {
        body_name: String,
        lat: f64,
        lon: f64,
        alt: Option<f64>,
    },
    Barycenter {
        body_name: String,
        scale: f64,
    },
    Manifest,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeAxis {
    pub start_m: f64,
    pub step_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryCenter {
    Receiver,
    Anchor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelKind {
    Static,
    TimeVariable,
}

pub fn source_model_kind(format: &str) -> Option<ModelKind> {
    match format {
        "gfc" => Some(ModelKind::Static),
        "gfct" => Some(ModelKind::TimeVariable),
        _ => None,
    }
}

pub fn parse_model_kind(tok: &str) -> Option<ModelKind> {
    match tok {
        "static" => Some(ModelKind::Static),
        "time_variable" => Some(ModelKind::TimeVariable),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelHead {
    pub gm_m3_s2: f64,
    pub radius_m: f64,
    pub norm: crate::archivar::gfc::Norm,
    pub tide_system: Option<String>,
    pub max_degree: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SourceExtract {
    #[default]
    Field,
    First,
    Last,
    LastRow,
    Quantity,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceField {
    pub key: String,
    pub name: String,
    pub unit: String,
    pub extract: SourceExtract,
    pub where_clause: Option<String>,
    pub source_column: Option<usize>,
    pub source_key: Option<String>,
    pub alt_offset: Option<f64>,
    pub alt_min_offset: Option<f64>,
    pub alt_max_offset: Option<f64>,
}

impl SourceField {
    pub fn source_ref(&self, block: &SourceBlock) -> String {
        format!("{}#{}", block.url, self.key)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SourcePosition {
    Fixed {
        lat: f64,
        lon: f64,
    },
    Moving {
        lat_key: String,
        lon_key: String,
    },
    At {
        body: String,
        frame: String,
        distance_au: Option<f64>,
    },
    Sky {
        frame: String,
        ra_key: String,
        dec_key: String,
        epoch: String,
        plx_key: Option<String>,
        dist_key: Option<String>,
    },
    Absent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceBlock {
    pub url: String,
    pub terms: Option<String>,
    pub origin: Option<String>,
    pub ttl: Option<u64>,
    pub position: SourcePosition,
    pub anchor: Option<Anchor>,
    pub alt_ref: Option<f64>,
    pub alt_key: Option<String>,
    pub datum: Option<String>,
    pub time: Option<String>,
    pub time_key: Option<String>,
    pub time_parts: Option<Vec<String>>,
    pub time_scale: Option<String>,
    pub instrument: Option<String>,
    pub station: Option<String>,
    pub artifact: Option<String>,
    pub sha256: Option<String>,
    pub coverage: Option<String>,
    pub format: Option<String>,
    pub compiler: Option<String>,
    pub medium: Option<MediumLine>,
    pub channels: Vec<ChannelDescriptor>,
    pub fields: Vec<SourceField>,
}

impl SourceBlock {
    pub fn field(&self, key: &str) -> Option<&SourceField> {
        self.fields.iter().find(|field| field.key == key)
    }
}
#[derive(Clone)]
pub struct SourceConfig {
    pub ttl: u64,
    pub url: String,
    pub definition_id: Option<String>,
    pub origin: Option<String>,
    pub compiler: Option<String>,
    pub terms: Option<String>,
    pub medium: Option<MediumLine>,
    pub band: Option<String>,
    pub footprint: Option<String>,
    pub witness: Option<String>,
    pub rights_identifier: Option<String>,
    pub rights_scheme: Option<String>,
    pub rights_uri: Option<String>,
    pub anchor: Option<Anchor>,
    pub format: String,
    pub model_kind: Option<ModelKind>,
    pub head: Option<ModelHead>,
    pub extracts: Vec<Extract>,
    pub channels: Vec<ChannelDescriptor>,
    pub headers: Vec<(String, String)>,
    pub post_body: Option<String>,
    pub target: Option<String>,
    pub catalog: Option<String>,
    pub range: Option<RangeAxis>,
    pub max_freq: Option<f64>,
    pub min_freq: Option<f64>,
    pub body: Option<String>,
    pub stations_url: Option<String>,
    pub stations_path: String,
    pub stations_lat: String,
    pub stations_lon: String,
    pub stations_id: String,
    pub hapi_fill: HashMap<String, f64>,
    pub flux_from_mag: Option<String>,
    pub abs_mag_from: Option<String>,
    pub catalog_epoch: Option<f64>,
    pub repeat_ra_bins: u32,
    pub fanout_cap: u32,
    pub fanout_center: Option<QueryCenter>,
    pub stations_flatten: String,
    pub stations_filter: Option<(String, String)>,
    pub fanout_delay: u64,
    pub sha256: Option<String>,
    pub window: Option<(f64, f64)>,
    pub live_only: bool,
    pub station_code: Option<String>,
    pub cgm_lat: Option<f64>,
    pub cgm_source: Option<String>,
    pub geomag_lat: Option<f64>,
    pub weberin_role: Option<WeberinRole>,
}

impl SourceConfig {
    pub fn frame(&self) -> Frame {
        self.anchor
            .as_ref()
            .map(Anchor::frame)
            .unwrap_or(Frame::Manifest)
    }
    pub fn advection(&self) -> f64 {
        self.medium
            .as_ref()
            .and_then(|m| m.advection_measured())
            .unwrap_or(SLOT_ABSENT)
    }
}

pub const J2000_EPOCH: f64 = 2451545.0;

pub const J2000_UNIX_OFFSET: f64 = 946_728_000.0;

pub const SECONDS_PER_DAY: f64 = 86400.0;

pub const PARSEC_M: f64 = 3.085677581e16;

pub const NO_CADENCE: u64 = 1 << 25;

pub const C_LIGHT: f64 = 299792458.0;

pub const HUBBLE_H0: f64 = 70000.0 / (PARSEC_M * 1.0e6);

pub const MAS_YR_TO_RAD_S: f64 = 4.84813681109536e-9 / 31557600.0;

pub const GAUSS_K: f64 = 0.01720209895;

pub type SampleRecord = (
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
);

pub fn frame_body_name(frame: &Frame) -> String {
    match frame {
        Frame::Surface { body_name, .. } | Frame::Barycenter { body_name, .. } => body_name.clone(),
        Frame::Manifest => String::new(),
    }
}

#[cfg(test)]
mod model_kind_tests {
    use super::*;

    #[test]
    fn gfc_is_the_static_icgem_format() {
        assert_eq!(source_model_kind("gfc"), Some(ModelKind::Static));
    }

    #[test]
    fn gfct_is_the_time_variable_icgem_format() {
        assert_eq!(source_model_kind("gfct"), Some(ModelKind::TimeVariable));
    }

    #[test]
    fn an_unknown_format_carries_no_guessed_kind() {
        assert_eq!(source_model_kind("ephemeris_binary"), None);
    }
}

#[cfg(test)]
mod station_thread_tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn icrs_at_reproduces_the_erfa_c2t06a_reference() {
        let props = BodyProperties {
            alpha0_deg: 0.0,
            dalpha0_dt_deg_per_century: -0.641,
            delta0_deg: 90.0,
            ddelta0_dt_deg_per_century: -0.557,
            w0_deg: 190.147,
            dw_dt_deg_per_day: 360.9856235,
            radius_m: 6_378_136.6,
            flattening: Some(1.0 / 298.25642),
            gm: None,
            j2: None,
            j4: None,
            radii_b: None,
            radii_c: None,
            nutation: None,
            omega_g: None,
        };
        let eph = BodyEphemeris {
            granules: vec![ChebyshevGranule {
                t0_jd: 2_451_544.0,
                dt_jd: 32.0,
                cx: [0.0; CHEBYSHEV_N],
                cy: [0.0; CHEBYSHEV_N],
                cz: [0.0; CHEBYSHEV_N],
            }],
            rotation_matrices: Vec::new(),
            props: Some(props),
            medium: None,
            orbit: None,
            granule_hint: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        };
        let mut map: HashMap<String, BodyEphemeris> = HashMap::new();
        map.insert("earth".to_string(), eph);
        let tdb = -43135.81611374784;
        let thread = StationThread {
            body_name: "earth".to_string(),
            lat: 52.0,
            lon: 13.0,
            alt: 100.0,
        };
        let got = thread.icrs_at(tdb, &map).expect("earth station resolves");
        let want = [
            -1_535_738.644_557_682_6,
            3_622_887.555_624_068_7,
            5_002_940.656_464_58,
        ];
        for k in 0..3 {
            assert!(
                (got[k] - want[k]).abs() < 0.1,
                "ERFA eraC2t06a icrs_at[{k}]: got {}, want {}",
                got[k],
                want[k]
            );
        }
    }
}
