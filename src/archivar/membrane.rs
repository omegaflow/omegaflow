use super::*;
use crate::mathematikerin::channel::{
    Boundary, FluxKind, Medium, TransportOp, descriptor_for_channel_ref,
};

type FieldModelEntry = (
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<f64>,
    Option<f64>,
);
type FieldModelMap = std::collections::HashMap<String, FieldModelEntry>;

fn field_model_definition() -> &'static FieldModelMap {
    static MODEL: std::sync::OnceLock<FieldModelMap> = std::sync::OnceLock::new();
    MODEL.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        for line in include_str!("../../phi/field_model_definition.tsv").lines() {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() >= 4 {
                let aperture = p.get(4).filter(|s| !s.is_empty()).copied();
                let freq = p.get(5).and_then(|s| s.parse::<f64>().ok());
                let tau = p.get(6).and_then(|s| s.parse::<f64>().ok());
                m.entry(format!("{}\t{}", p[0], p[1]))
                    .or_insert((p[2], p[3], aperture, freq, tau));
            }
        }
        m
    })
}

pub fn field_config_from(field: &SourceField) -> FieldConfig {
    FieldConfig {
        key: field.key.clone(),
        name: field.name.clone(),
        band_id: None,
        tau: 0.0,
        tau_src: TauSource::Pending,
        unit: field.unit.clone(),
        freq: crate::spectral::SPECTRAL_NO_BAND,
        bin_width: crate::spectral::SPECTRAL_NO_BAND,
        fold: None,
        aperture: Aperture::None,
    }
}

fn field_configs_mut(ext: &mut Extract) -> Vec<&mut FieldConfig> {
    match ext {
        Extract::Field(fc)
        | Extract::Count(fc)
        | Extract::LastRow(fc)
        | Extract::ObjLast(fc)
        | Extract::Path(fc)
        | Extract::Deep(fc)
        | Extract::Regex(fc) => vec![fc],
        Extract::First(fc, _) | Extract::Last(fc, _) => vec![fc],
        Extract::Map { fields, .. }
        | Extract::CelestialMap { fields, .. }
        | Extract::ProfileMap { fields, .. }
        | Extract::EpnCore { fields, .. }
        | Extract::Rows { fields, .. }
        | Extract::Flatten { fields, .. }
        | Extract::CmrPolygon { fields, .. }
        | Extract::CelestialPolygon { fields, .. }
        | Extract::KeplerMap { fields, .. } => fields.iter_mut().collect(),
        _ => Vec::new(),
    }
}

fn resolve_field_config(field: &mut FieldConfig, definition_id: &str) {
    if field.fold.is_some() || field.tau_src == TauSource::Measured {
        return;
    }
    let model_key = format!("{definition_id}\t{}", field.key);
    let Some((_, _, aperture_class, model_freq, model_tau)) =
        field_model_definition().get(&model_key)
    else {
        return;
    };
    if let Some(class) = aperture_class {
        if let Some(aperture) = Aperture::of_class(class) {
            field.aperture = aperture;
        } else {
            eprintln!(
                "field model refused: unknown aperture class {class} for {model_key}"
            );
        }
    }
    if field.band_id.is_none() {
        if let Some(freq) = model_freq {
            field.freq = *freq;
        }
    }
    if let Some(tau) = model_tau {
        if tau.is_finite() && *tau >= 0.0 {
            field.tau = *tau;
            field.tau_src = TauSource::Measured;
        }
    }
}

pub fn resolve_field_configs(src: &mut SourceConfig) {
    let Some(definition_id) = src.definition_id.clone() else {
        return;
    };
    if definition_id.is_empty() {
        return;
    }
    for ext in &mut src.extracts {
        for field in field_configs_mut(ext) {
            resolve_field_config(field, &definition_id);
        }
    }
}

pub const NAIF_LSK_TTL_SECS: u64 = 86400;

pub const NAIF_LSK_EMBEDDED: &str = include_str!("kernels/naif0012.tls");

pub fn embedded_lsk() -> Option<LeapSeconds> {
    crate::lsk::parse(NAIF_LSK_EMBEDDED)
}

pub fn zustand_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("OMEGAFLOW_STATE") {
        return std::path::PathBuf::from(dir);
    }
    if let Ok(dir) = std::env::var("OMEGAFLOW_ZUSTAND") {
        return std::path::PathBuf::from(dir);
    }
    if let Ok(work) = std::env::var("OMEGAFLOW_WORK") {
        return std::path::PathBuf::from(work).join("state");
    }
    if let Ok(home) = std::env::var("HOME") {
        return std::path::PathBuf::from(home).join("projects/omegaflow-work/state");
    }
    std::path::PathBuf::from("state")
}

pub fn state_asset(rel: &str) -> std::path::PathBuf {
    let state_candidate = zustand_dir().join(rel);
    if state_candidate.exists() {
        return state_candidate;
    }
    resolve_asset(rel)
}

pub fn resolve_asset(rel: &str) -> std::path::PathBuf {
    let cwd_candidate = std::path::PathBuf::from(rel);
    if cwd_candidate.exists() {
        return cwd_candidate;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let exe_candidate = dir.join(rel);
        if exe_candidate.exists() {
            return exe_candidate;
        }
    }
    if !rel.starts_with('.') {
        eprintln!("asset {} absent (CWD {:?})", rel, std::env::current_dir());
    }
    cwd_candidate
}

pub const SURFACE_MOTION_DT: f64 = 0.01;

pub const MAX_SAMPLES: usize = 1 << 22;

pub struct TemporalRing {
    pub static_in: usize,
    pub temporal_in: usize,
    pub temporal_kept: usize,
    pub temporal_dropped: usize,
}

pub fn is_static(sample: &Sample) -> bool {
    matches!(sample.source, SampleSource::Ephemeris)
}

pub fn temporal_ring(
    static_catalog: &[Sample],
    temporal: &mut Vec<Sample>,
    cap: usize,
) -> TemporalRing {
    let temporal_in = temporal.len();
    if temporal.len() > cap {
        temporal.sort_by(|a, b| b.epoch.total_cmp(&a.epoch));
        temporal.truncate(cap);
    }
    TemporalRing {
        static_in: static_catalog.len(),
        temporal_in,
        temporal_kept: temporal.len(),
        temporal_dropped: temporal_in.saturating_sub(temporal.len()),
    }
}

pub fn sense_membrane(buf: &Buffer, ctx: MembraneCtx<'_>, records: &mut Vec<SampleRecord>) {
    query_hash(&buf.cache, ctx, records);
    for sh in &buf.spectral {
        let Some(p) = sh.motion.at(ctx.t2, sh.epoch, ctx.eph) else {
            continue;
        };
        let Some(p2) = sh.motion.at(ctx.t2 + 1e-3, sh.epoch, ctx.eph) else {
            continue;
        };
        let ddx = p[0] - ctx.center[0];
        let ddy = p[1] - ctx.center[1];
        let ddz = p[2] - ctx.center[2];
        if ddx * ddx + ddy * ddy + ddz * ddz > ctx.pad * ctx.pad {
            continue;
        }
        let vx = (p2[0] - p[0]) / 1e-3;
        let vy = (p2[1] - p[1]) / 1e-3;
        let vz = (p2[2] - p[2]) / 1e-3;
        let ebv = sightline_ebv(sh, buf);
        let Some(ci) = crate::spectral::sed_to_bp_rp(&sh.bins, ebv) else {
            continue;
        };
        for &(freq, bin_width, val) in &sh.bins {
            records.push((
                p[0],
                p[1],
                p[2],
                val,
                sh.epoch,
                sh.ttl,
                sh.tau,
                0.0,
                sh.kernel_id,
                sh.channel_ref,
                slot_or_pad(sh.absorption),
                slot_or_pad(sh.advection),
                vx,
                vy,
                vz,
                if sh.redshift > 0.0 { sh.redshift } else { 0.0 },
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                ci,
                freq,
                bin_width,
                0.0,
                presence_flags(
                    None,
                    sh.absorption,
                    sh.advection,
                    if sh.redshift > 0.0 {
                        sh.redshift
                    } else {
                        SLOT_ABSENT
                    },
                ),
            ));
        }
    }
}

fn sightline_ebv(sh: &SpectralHash, buf: &Buffer) -> Option<f64> {
    let Motion::Spherical { rec } = &sh.motion else {
        return None;
    };
    let map = buf.bayestar.as_ref()?;
    let theta = (90.0 - rec.dec_deg).to_radians();
    let phi = rec.ra_deg.rem_euclid(360.0).to_radians();
    let idx = crate::bayestar::leaf_record(&map.query, theta, phi)? as usize;
    let bf = map.best_fit.get(idx)?;
    if !rec.plx_mas.is_finite() || rec.plx_mas <= 0.0 {
        return None;
    }
    let d_pc = 1000.0 / rec.plx_mas;
    let mu = crate::bayestar::mu_of_r_pc(d_pc)?;
    crate::bayestar::ebv_at(bf, mu)
}

pub struct SurfaceMotionParams<'a> {
    pub body_name: &'a str,
    pub lat: f64,
    pub lon: f64,
    pub alt: f64,
    pub speed: f64,
    pub track: f64,
    pub vrate: f64,
    pub t: f64,
    pub eph: &'a HashMap<String, BodyEphemeris>,
}

pub fn surface_motion(p: SurfaceMotionParams<'_>) -> Option<Motion> {
    let SurfaceMotionParams {
        body_name,
        lat,
        lon,
        alt,
        speed,
        track,
        vrate,
        t,
        eph,
    } = p;
    let p0 = body_fixed_to_icrs(body_name, lat, lon, alt, t, eph)?;
    let p1 = body_fixed_to_icrs(body_name, lat, lon, alt, t + 1.0, eph)?;
    let v_frame = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let latr = lat.to_radians();
    let lonr = lon.to_radians();
    let trk = track.to_radians();
    let v_e = speed * trk.sin();
    let v_n = speed * trk.cos();
    let v_ecef = [
        -v_e * lonr.sin() - v_n * latr.sin() * lonr.cos() + vrate * latr.cos() * lonr.cos(),
        v_e * lonr.cos() - v_n * latr.sin() * lonr.sin() + vrate * latr.cos() * lonr.sin(),
        v_n * latr.cos() + vrate * latr.sin(),
    ];
    let r = eph
        .get(body_name)
        .and_then(|e| e.props.as_ref())
        .map(|p| p.radius_m)?;
    let cl = latr.cos();
    let dt = SURFACE_MOTION_DT;
    let pp = body_fixed_to_icrs(
        body_name,
        lat + v_ecef[1] * dt / r,
        lon + v_ecef[0] * dt / (r * cl),
        alt + v_ecef[2] * dt,
        t,
        eph,
    )?;
    let v_rot = [
        (pp[0] - p0[0]) / dt,
        (pp[1] - p0[1]) / dt,
        (pp[2] - p0[2]) / dt,
    ];
    Some(Motion::Linear {
        p: p0,
        v: [
            v_frame[0] + v_rot[0],
            v_frame[1] + v_rot[1],
            v_frame[2] + v_rot[2],
        ],
    })
}

#[cfg(feature = "browser_relay")]
pub fn body_id_to_name(bodies: &[String], id: u32) -> Option<String> {
    if id == 0 {
        return None;
    }
    bodies.get((id - 1) as usize).cloned()
}

pub fn frame_motion(
    frame: &Frame,
    spd: Option<f64>,
    hdg: Option<f64>,
    t: f64,
    eph: &HashMap<String, BodyEphemeris>,
) -> Option<Motion> {
    match frame {
        Frame::Surface {
            body_name,
            lat,
            lon,
            alt,
            ..
        } => {
            let alt = (*alt)?;
            match (spd, hdg) {
                (Some(s), Some(h)) if s > 0.0 => surface_motion(SurfaceMotionParams {
                    body_name,
                    lat: *lat,
                    lon: *lon,
                    alt,
                    speed: s,
                    track: h,
                    vrate: 0.0,
                    t,
                    eph,
                }),
                _ => {
                    if eph.get(body_name).and_then(|e| e.props.as_ref()).is_some() {
                        Some(Motion::Surface {
                            body_name: body_name.clone(),
                            lat: *lat,
                            lon: *lon,
                            alt,
                        })
                    } else {
                        None
                    }
                }
            }
        }
        Frame::Barycenter {
            body_name, scale, ..
        } => {
            if eph.get(body_name).is_some() {
                Some(Motion::Barycenter {
                    body_name: body_name.clone(),
                    scale: *scale,
                })
            } else {
                None
            }
        }
        Frame::Manifest => None,
    }
}

pub fn leap_seconds(time: &Arc<Mutex<Option<LeapSeconds>>>) -> Option<LeapSeconds> {
    match time.lock() {
        Ok(guard) => guard.clone(),
        Err(_) => None,
    }
}

pub fn system_now(time: &Arc<Mutex<Option<LeapSeconds>>>) -> Option<f64> {
    match leap_seconds(time) {
        Some(lsk) => lsk.system_now_tdb(),
        None => None,
    }
}

pub fn medium_reach(
    channel_ref: u8,
    age: f64,
    medium: Option<&crate::media::MediumParams>,
    advection: f64,
) -> Option<f64> {
    let desc = descriptor_for_channel_ref(channel_ref)?;
    if age == 0.0 {
        return Some(0.0);
    }
    match desc.op {
        TransportOp::Maxwell | TransportOp::Poisson => Some(C_LIGHT * age),
        TransportOp::Wave => match desc.medium {
            Medium::ElasticSolid => {
                let speed = if desc.boundary == Boundary::FreeSurface {
                    medium?.s_wave_m_s?
                } else {
                    medium?.p_wave_m_s?
                };
                Some(speed * age)
            }
            Medium::Fluid => Some(medium?.sound_speed_m_s? * age),
            Medium::Vacuum => None,
            Medium::Plasma => None,
        },
        TransportOp::Flux(FluxKind::Fourier) => {
            Some((2.0 * medium?.thermal_diffusivity_m2_s? * age).sqrt())
        }
        TransportOp::Flux(FluxKind::Fick) => {
            Some((2.0 * medium?.molecular_diffusivity_m2_s? * age).sqrt())
        }
        TransportOp::Flux(_) => None,
        TransportOp::Advective => slot_measured(advection).then_some(advection * age),
        TransportOp::Creep => None,
    }
}

pub fn granule_span_seconds(e: &BodyEphemeris) -> Option<f64> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for g in &e.granules {
        if !(g.t0_jd.is_finite() && g.dt_jd.is_finite() && g.dt_jd > 0.0) {
            continue;
        }
        lo = lo.min(g.t0_jd - g.dt_jd);
        hi = hi.max(g.t0_jd + g.dt_jd);
    }
    let span = (hi - lo) * 86400.0;
    (span.is_finite() && span > 0.0).then_some(span)
}

pub fn body_anchor_samples(
    name: &str,
    eph: &HashMap<String, BodyEphemeris>,
    epoch: f64,
) -> Vec<Sample> {
    let mut out = Vec::new();
    let Some(be) = eph.get(name) else {
        return out;
    };
    let Some(props) = be.props.as_ref() else {
        eprintln!("body {name}: the ephemeris carries no props — no anchor");
        return out;
    };
    let radius = props.radius_m;
    if !(radius.is_finite() && radius > 0.0) {
        eprintln!("body {name}: props carry no finite radius — no anchor");
        return out;
    }
    let Some(ttl) = granule_span_seconds(be) else {
        eprintln!("body {name}: granules carry no finite span — no anchor");
        return out;
    };
    let Some(gravity) = force_id_of("gravity") else {
        eprintln!("body {name}: the registry carries no gravity handle — no anchor");
        return out;
    };
    let motion = Motion::Barycenter {
        body_name: name.to_string(),
        scale: 1.0,
    };
    let Some((anchor_vmax, anchor_amax, anchor_p0)) = law_bounds(&motion, epoch, 0.0, eph) else {
        return out;
    };
    let mut push = |val: f64, tau: f64, freq: f64, bin_width: f64, suffix: &str| {
        out.push(Sample {
            source: SampleSource::Ephemeris,
            epoch,
            ttl,
            extent: radius,
            tau,
            kernel_id: 0.0,
            channel_ref: Some(gravity as f64),
            absorption: absorption_for_force(gravity, 0.0),
            advection: 0.0,
            anchor_vmax,
            anchor_amax,
            anchor_p0,
            motion: motion.clone(),
            val,
            name: format!("{name}.{suffix}"),
            z_flux: SLOT_ABSENT,
            freq,
            bin_width,
            color_index: 0.0,
            phase: None,
        });
    };
    if let Some(gm) = props.gm.filter(|v| v.is_finite() && *v > 0.0) {
        push(gm, f64::INFINITY, 0.0, 0.0, "mass");
    } else {
        eprintln!("body {name}: props carry no finite gm — the mass channel stays absent");
    }
    if let Some((omega_g, sigma)) = props
        .omega_g
        .filter(|(w, s)| w.is_finite() && *w > 0.0 && s.is_finite())
    {
        push(omega_g, 1.0 / omega_g, omega_g, sigma, "omega_g");
    } else {
        eprintln!("body {name}: props carry no omega_g — the rotation channel stays absent");
    }
    out
}

pub fn all_body_anchor_samples(eph: &HashMap<String, BodyEphemeris>) -> Vec<Sample> {
    let mut names: Vec<&String> = eph.keys().collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let Some(be) = eph.get(name) else { continue };
        let Some(epoch) = body_record_epoch(be) else {
            continue;
        };
        out.extend(body_anchor_samples(name, eph, epoch));
    }
    out
}

pub fn signal_reach(
    channel_ref: f64,
    advection: f64,
    age: f64,
    freq: f64,
    bin_width: f64,
) -> Option<f64> {
    propagation_speed(channel_ref, advection, freq, bin_width).map(|v| v * age)
}

pub fn enclosure_rho(vmax: f64, amax: f64, dt: f64, pad: f64) -> f64 {
    vmax * dt + 0.5 * amax * dt * dt + pad
}

pub fn dispatch_reach(fields: &[FieldConfig], src_ttl: f64, advection: f64) -> Option<f64> {
    let mut reach: Option<f64> = None;
    for fc in fields {
        let (_, channel) = field_physics(&fc.key);
        if let Some(rr) = channel.and_then(|channel_ref| {
            signal_reach(
                channel_ref as f64,
                advection,
                src_ttl * 64.0,
                fc.freq,
                fc.bin_width,
            )
        }) {
            reach = Some(reach.map_or(rr, |prev| prev.max(rr)));
        }
    }
    reach
}

pub fn anchor_velocity(
    frame: &Frame,
    now: f64,
    eph: &HashMap<String, BodyEphemeris>,
) -> Option<[f64; 3]> {
    match frame {
        Frame::Surface { body_name, .. } => body_barycenter_velocity(body_name, now, eph),
        Frame::Barycenter { body_name, scale } => body_barycenter_velocity(body_name, now, eph)
            .map(|[x, y, z]| [x * scale, y * scale, z * scale]),
        Frame::Manifest => None,
    }
}

pub fn flat_propagation_speed(channel_ref: f64, advection: f64) -> Option<f64> {
    let desc = descriptor_for_channel_ref(channel_ref as u8)?;
    match desc.op {
        TransportOp::Maxwell | TransportOp::Poisson => Some(C_LIGHT),
        TransportOp::Advective => slot_measured(advection).then_some(advection),
        _ => None,
    }
}

pub fn propagation_speed(
    channel_ref: f64,
    advection: f64,
    freq: f64,
    bin_width: f64,
) -> Option<f64> {
    if let Some(v) = crate::mathematikerin::dispersion::v_at(channel_ref as u8, freq, bin_width) {
        return Some(v);
    }
    flat_propagation_speed(channel_ref, advection)
}

pub fn wire_extent(extent: f64) -> f64 {
    if extent.is_finite() { extent } else { 0.0 }
}

pub fn sensor_config(name: &str) -> Option<BrowserSensor> {
    let kl = name.to_lowercase();
    let (force, kernel, ttl, unit, tau) = if kl.contains("temperature")
        || kl.contains("temp")
        || kl == "thermistor"
    {
        (force_id_of("thermal")?, 3, 60.0, "", Some(3600.0))
    } else if kl.contains("pressure") || kl.contains("baro") || kl == "pres" {
        (force_id_of("diffusion")?, 3, 60.0, "", Some(3600.0))
    } else if kl.contains("humidity") || kl.contains("humid") || kl == "rh" || kl == "moisture" {
        (force_id_of("thermal")?, 3, 300.0, "", Some(3600.0))
    } else if (kl.contains("wind") && kl.contains("speed"))
        || kl == "windspeed"
        || kl == "anemometer"
        || (kl.contains("wind") && kl.contains("dir"))
        || kl == "winddirection"
        || kl == "winddir"
        || kl == "vane"
    {
        (force_id_of("diffusion")?, 3, 10.0, "", Some(3600.0))
    } else if kl.contains("mic")
        || kl.contains("audio")
        || kl.contains("sound")
        || kl.contains("noise")
        || kl == "spl"
    {
        (force_id_of("acoustic")?, 1, 0.01, "", None)
    } else if kl.contains("light")
        || kl.contains("lux")
        || kl.contains("lumin")
        || kl.contains("irradiance")
    {
        (force_id_of("em")?, 0, 10.0, "", None)
    } else if kl.contains("battery")
        && (kl.contains("level") || kl.contains("pct") || kl.contains("soc"))
    {
        (force_id_of("electric")?, 0, 60.0, "%", Some(60.0))
    } else if kl.contains("battery") && (kl.contains("volt") || kl == "voltage") {
        (force_id_of("electric")?, 0, 60.0, "v", Some(60.0))
    } else if kl.contains("battery") && kl.contains("current") {
        (force_id_of("electric")?, 0, 10.0, "a", Some(10.0))
    } else if kl.contains("co2")
        || kl.contains("voc")
        || kl.contains("pm2")
        || kl.contains("pm10")
        || kl.contains("gas")
    {
        (force_id_of("thermal")?, 3, 300.0, "", None)
    } else if kl.contains("spo2") || kl.contains("oxygen") || kl.contains("sao2") || kl == "o2" {
        (force_id_of("diffusion")?, 3, 10.0, "%", None)
    } else if kl.contains("magnet") || kl.contains("compass") || kl.contains("b_field") {
        (force_id_of("em")?, 0, 10.0, "", None)
    } else if kl.contains("accelerometer")
        || kl.contains("acc")
        || kl.contains("vibration")
        || kl.contains("gyro")
    {
        (force_id_of("seismic-body")?, 1, 1.0, "", None)
    } else if kl.contains("gravity") {
        (force_id_of("gravity")?, 0, 10.0, "", None)
    } else if kl.contains("camera") || kl.contains("video") {
        (force_id_of("em")?, 0, 1.0 / 30.0, "", None)
    } else if kl.contains("battery") && kl.contains("charging") {
        (force_id_of("electric")?, 0, 60.0, "1", Some(60.0))
    } else if kl.contains("gps")
        || kl.contains("gnss")
        || kl.contains("speed")
        || kl.contains("velocity")
        || kl.contains("track")
        || kl.contains("heading")
        || kl.contains("course")
        || kl.contains("bearing")
    {
        if kl.contains("speed") || kl.contains("velocity") {
            (force_id_of("advective")?, 1, 10.0, "m/s", None)
        } else if kl.contains("track")
            || kl.contains("heading")
            || kl.contains("course")
            || kl.contains("bearing")
        {
            (force_id_of("em")?, 0, 10.0, "deg", None)
        } else {
            return None;
        }
    } else if kl == "hr" || kl.contains("heart") || kl.contains("bpm") {
        (force_id_of("diffusion")?, 3, 10.0, "bpm", None)
    } else if kl.contains("cadence") {
        (force_id_of("advective")?, 1, 10.0, "1/min", None)
    } else if kl.starts_with("event.") {
        (force_id_of("em")?, 0, 10.0, "", None)
    } else {
        return None;
    };
    Some(BrowserSensor {
        key: name.into(),
        channel_ref: force,
        kernel,
        ttl,
        tau,
        unit: unit.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declared_unit_names_what_the_sender_carries() {
        assert_eq!(sensor_config("battery.voltage").expect("sensor").unit, "v");
        assert_eq!(sensor_config("battery.current").expect("sensor").unit, "a");
        assert_eq!(sensor_config("battery.level").expect("sensor").unit, "%");
        assert_eq!(sensor_config("battery.charging").expect("sensor").unit, "1");
    }

    #[test]
    fn the_battery_family_carries_the_electric_force() {
        assert_eq!(
            sensor_config("battery.level").expect("sensor").channel_ref,
            6
        );
        assert_eq!(
            sensor_config("battery.voltage")
                .expect("sensor")
                .channel_ref,
            6
        );
        assert_eq!(
            sensor_config("battery.current")
                .expect("sensor")
                .channel_ref,
            6
        );
        assert_eq!(
            sensor_config("battery.charging")
                .expect("sensor")
                .channel_ref,
            6
        );
    }

    #[test]
    fn the_electric_force_carries_the_inverse_square_kernel() {
        assert_eq!(sensor_config("battery.level").expect("sensor").kernel, 0);
        assert_eq!(sensor_config("battery.voltage").expect("sensor").kernel, 0);
        assert_eq!(sensor_config("battery.current").expect("sensor").kernel, 0);
        assert_eq!(sensor_config("battery.charging").expect("sensor").kernel, 0);
    }

    #[test]
    fn the_meteo_series_carry_the_hourly_relaxation() {
        assert_eq!(
            sensor_config("temperature").expect("sensor").tau,
            Some(3600.0)
        );
        assert_eq!(sensor_config("pressure").expect("sensor").tau, Some(3600.0));
        assert_eq!(sensor_config("humidity").expect("sensor").tau, Some(3600.0));
        assert_eq!(
            sensor_config("wind.speed").expect("sensor").tau,
            Some(3600.0)
        );
        assert_eq!(
            sensor_config("wind.direction").expect("sensor").tau,
            Some(3600.0)
        );
    }

    #[test]
    fn the_battery_tau_lives_in_the_registry_not_the_wire() {
        assert_eq!(
            sensor_config("battery.level").expect("sensor").tau,
            Some(60.0)
        );
        assert_eq!(
            sensor_config("battery.voltage").expect("sensor").tau,
            Some(60.0)
        );
        assert_eq!(
            sensor_config("battery.current").expect("sensor").tau,
            Some(10.0)
        );
        assert_eq!(
            sensor_config("battery.charging").expect("sensor").tau,
            Some(60.0)
        );
        assert_eq!(
            sensor_config("temperature").expect("sensor").tau,
            Some(3600.0)
        );
    }

    #[test]
    fn the_undeclared_wire_unit_stays_absent() {
        assert_eq!(sensor_config("temperature").expect("sensor").unit, "");
        assert_eq!(sensor_config("wind.speed").expect("sensor").unit, "");
    }

    #[test]
    fn the_spo2_sensor_carries_the_diffusion_force_and_percent_unit() {
        let spo2 = sensor_config("spo2").expect("sensor");
        assert_eq!(spo2.unit, "%");
        assert_eq!(spo2.channel_ref, 3);
        assert_eq!(spo2.kernel, 3);
        assert_eq!(spo2.tau, None);
    }

    #[test]
    fn the_gnss_speed_carries_the_advective_force_and_metre_per_second() {
        let speed = sensor_config("gnss.speed").expect("sensor");
        assert_eq!(speed.unit, "m/s");
        assert_eq!(speed.channel_ref, 4);
        assert_eq!(speed.kernel, 1);
    }

    #[test]
    fn the_gnss_track_carries_the_em_force_and_degrees() {
        let track = sensor_config("gnss.track").expect("sensor");
        assert_eq!(track.unit, "deg");
        assert_eq!(track.channel_ref, 0);
        assert_eq!(track.kernel, 0);
    }

    #[test]
    fn the_gnss_position_and_quality_metrics_stay_absent() {
        assert!(sensor_config("gnss.lat").is_none());
        assert!(sensor_config("gnss.lon").is_none());
        assert!(sensor_config("gnss.alt").is_none());
        assert!(sensor_config("gnss.hdop").is_none());
        assert!(sensor_config("gnss.sats").is_none());
    }

    #[test]
    fn a_shelf_covered_band_answers_the_measured_v_through_the_wiring() {
        let v = propagation_speed(5.0, 0.0, 0.05, 0.0166667)
            .expect("the 0.05 Hz Rayleigh band carries a speed");
        assert!(
            (v - 2899.8).abs() < 1e-6,
            "the cone carries the measured 2899.8 m/s, not the flat 3000: {v}"
        );
        let reach = signal_reach(5.0, 0.0, 10.0, 0.05, 0.0166667)
            .expect("the Rayleigh band carries a reach");
        assert!(
            (reach - 2899.8 * 10.0).abs() < 1e-6,
            "the signal cone is v(f)·age: {reach}"
        );
    }

    #[test]
    fn an_uncovered_earth_band_carries_no_flat_fallback() {
        assert_eq!(
            propagation_speed(5.0, 0.0, 0.07, 0.0),
            None,
            "0.07 Hz lies above the Rayleigh rows — no earth speed is invented"
        );
        assert_eq!(
            propagation_speed(0.0, 0.0, 5.0e14, 0.0),
            Some(C_LIGHT),
            "an em band without a shelf row carries c"
        );
        assert_eq!(
            propagation_speed(8.0, 0.0, 440.0, 0.0),
            None,
            "acoustic carries no flat carrier without a body medium"
        );
        assert_eq!(
            propagation_speed(4.0, 12.5, 0.0, 0.0),
            Some(12.5),
            "the advective force carries its advection, not the shelf"
        );
        assert_eq!(
            propagation_speed(4.0, 0.0, 0.0, 0.0),
            Some(0.0),
            "a measured 0.0 advection carries speed 0, never the base"
        );
        assert_eq!(
            propagation_speed(4.0, SLOT_ABSENT, 0.0, 0.0),
            None,
            "absent advection has no propagation term"
        );
        assert_eq!(
            signal_reach(5.0, 0.0, 10.0, 0.07, 0.0),
            None,
            "an uncovered earth band carries no flat cone"
        );
    }

    #[test]
    fn the_f32_wgsl_selection_stays_within_tolerance_of_the_f64_wiring() {
        let flat = |ft: u8, advection: f32| -> Option<f32> {
            match ft {
                0 | 2 | 6 => Some(C_LIGHT as f32),
                4 => slot_measured(advection as f64).then_some(advection),
                _ => None,
            }
        };
        let fixtures: [(u8, f64, f64, f64); 8] = [
            (5, 0.0, 0.05, 0.0166667),
            (5, 0.0, 0.005, 0.0016667),
            (5, 0.0, 0.07, 0.0),
            (0, 0.0, 9.861594e15, 0.0),
            (0, 0.0, 5.0e14, 0.0),
            (4, 12.5, 0.0, 0.0),
            (4, 0.0, 0.0, 0.0),
            (4, -1.0, 0.0, 0.0),
        ];
        for (ft, adv, freq, bw) in fixtures {
            let cpu = propagation_speed(ft as f64, adv, freq, bw);
            let gpu = crate::mathematikerin::dispersion::v_at_f32(ft, freq as f32, bw as f32)
                .or_else(|| flat(ft, adv as f32));
            match (cpu, gpu) {
                (Some(c), Some(g)) => {
                    if c == 0.0 {
                        assert_eq!(g, 0.0, "cpu/wgsl agreement at force {ft}: zero speed");
                    } else {
                        let rel = ((g as f64 - c) / c).abs();
                        assert!(
                            rel < 1e-4,
                            "cpu/wgsl parity: force {ft} at {freq} Hz — wgsl {g} cpu {c} rel {rel}"
                        );
                    }
                }
                (None, None) => {}
                (c, g) => panic!("cpu/wgsl disagreement: force {ft} — wgsl {g:?} cpu {c:?}"),
            }
        }
    }

    fn measurement_field(key: &str, name: &str, unit: &str) -> SourceField {
        SourceField {
            key: key.to_string(),
            name: name.to_string(),
            unit: unit.to_string(),
            extract: SourceExtract::Field,
            where_clause: None,
            source_column: Some(0),
            source_key: None,
            alt_offset: None,
            alt_min_offset: None,
            alt_max_offset: None,
        }
    }

    #[test]
    fn field_config_from_carries_the_measurement_alone() {
        let field = measurement_field("psfMag_g", "psfMag_g", "mag");
        let fc = field_config_from(&field);
        assert_eq!(fc.key, "psfMag_g");
        assert_eq!(fc.name, "psfMag_g");
        assert_eq!(fc.unit, "mag");
        assert_eq!(fc.aperture, Aperture::None);
        assert_eq!(fc.freq, crate::spectral::SPECTRAL_NO_BAND);
        assert_eq!(fc.tau_src, TauSource::Pending);
        assert_eq!(fc.tau, 0.0);
    }

    #[test]
    fn the_membrane_resolves_band_and_aperture_from_the_definition_id() {
        let field = measurement_field("psfMag_g", "psfMag_g", "mag");
        let mut fc = field_config_from(&field);
        resolve_field_config(&mut fc, "104ea636ce87dfa0");
        assert_eq!(fc.aperture, Aperture::None);
        assert_eq!(fc.tau_src, TauSource::Pending);

        let field = measurement_field(
            "JADES-GS-z10-0/data_f090w.0.mean",
            "JADES-GS-z10-0/data_f090w.0.mean",
            "Jy",
        );
        let mut fc = field_config_from(&field);
        resolve_field_config(&mut fc, "18dbb3c8a6c3062e");
        assert_eq!(fc.freq, 3.323078e+14);
        assert_eq!(fc.tau_src, TauSource::Pending);

        let field = measurement_field("flux", "flux", "W/m2");
        let mut fc = field_config_from(&field);
        resolve_field_config(&mut fc, "757d3674b6f08f1f");
        assert_eq!(fc.aperture, Aperture::Flux);
    }

    #[test]
    fn a_missing_definition_row_leaves_pending_instead_of_guessing() {
        let field = measurement_field("no_such_key", "no_such_key", "1");
        let mut fc = field_config_from(&field);
        resolve_field_config(&mut fc, "0000000000000000");
        assert_eq!(fc.freq, crate::spectral::SPECTRAL_NO_BAND);
        assert_eq!(fc.aperture, Aperture::None);
        assert_eq!(fc.tau_src, TauSource::Pending);
        assert_eq!(fc.tau, 0.0);
    }
}
