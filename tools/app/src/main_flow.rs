use omegaflow::archivar::PHI;
use omegaflow::archivar::inflate::gunzip;
use omegaflow_membrane::{omega::*, radiators::*};
use std::collections::{HashMap, HashSet};
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use omegaflow::archivar::extract::{ambiguous_field_names, series_channel_name};
use omegaflow::archivar::*;

pub fn spawn_ephemeris_bootstrap(
    sources: &[SourceConfig],
    guard: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    fetch_tx: mpsc::Sender<FetchResult>,
    time: std::sync::Arc<std::sync::Mutex<Option<LeapSeconds>>>,
    presences: &[PresenceSample],
    body_ephemerides: &HashMap<String, BodyEphemeris>,
) {
    if guard.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let mut fresh_items: Vec<(usize, SourceConfig, String)> = Vec::new();
    let mut rest_items: Vec<(usize, SourceConfig, String)> = Vec::new();
    let now_gate = system_now(&time);
    for (i, s) in sources.iter().enumerate() {
        if s.format != "ephemeris_binary" && s.format != "orbit_bin" {
            continue;
        }
        let Some(body) = &s.body else {
            continue;
        };
        let tmp_path = content_cache(&format!("omegaflow_eph_{body}.bin"));
        if cache_fresh(&tmp_path, s.ttl) {
            fresh_items.push((i, s.clone(), tmp_path));
            continue;
        }
        let (Some(now), Some(eph)) = (now_gate, body_ephemerides.get(body)) else {
            continue;
        };
        let Some(t_r) = body_record_epoch(eph) else {
            continue;
        };
        let (Some(props), Some(pos)) = (
            eph.props.as_ref(),
            body_barycenter_position(body, t_r, body_ephemerides),
        ) else {
            continue;
        };
        if !body_in_enclosure(presences, props, pos, t_r, now) {
            continue;
        }
        rest_items.push((i, s.clone(), tmp_path));
    }
    if fresh_items.is_empty() && rest_items.is_empty() {
        guard.store(false, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    let guard = guard.clone();
    let presences_owned: Vec<PresenceSample> = presences.to_vec();
    thread::spawn(move || {
        let lsk = match leap_seconds(&time) {
            Some(l) => l,
            None => {
                guard.store(false, std::sync::atomic::Ordering::SeqCst);
                return;
            }
        };
        let now = match lsk.system_now_tdb() {
            Some(t) => t,
            None => {
                guard.store(false, std::sync::atomic::Ordering::SeqCst);
                return;
            }
        };
        for (i, s, p) in fresh_items {
            load_ephemeris_cache(&fetch_tx, i, &s, &p, now, &lsk, &presences_owned);
        }
        let stale = rest_items;
        let mut present: Vec<(usize, SourceConfig, String)> = Vec::new();
        let mut missing: Vec<(usize, SourceConfig, String)> = Vec::new();
        for (i, s, p) in stale {
            if std::path::Path::new(&p).exists() {
                present.push((i, s, p));
            } else {
                missing.push((i, s, p));
            }
        }
        for (i, s, p) in &present {
            load_ephemeris_cache(&fetch_tx, *i, s, p, now, &lsk, &presences_owned);
        }
        let mut refresh = present;
        refresh.extend(missing.iter().cloned());
        download_ephemeris_batch(&refresh);
        for (i, s, p) in &missing {
            load_ephemeris_cache(&fetch_tx, *i, s, p, now, &lsk, &presences_owned);
        }
        guard.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

fn parse_shard_value(value: &str) -> Result<(usize, usize), String> {
    let (idx_text, n_text) = match value.split_once('/') {
        Some(pair) => pair,
        None => return Err(format!("--shard: value {} carries no / separator", value)),
    };
    let idx: usize = match idx_text.parse() {
        Ok(v) => v,
        Err(_) => return Err(format!("--shard: index {} is no number", idx_text)),
    };
    let n: usize = match n_text.parse() {
        Ok(v) => v,
        Err(_) => return Err(format!("--shard: count {} is no number", n_text)),
    };
    if n == 0 {
        return Err("--shard: count 0 carries no shard".to_string());
    }
    if idx >= n {
        return Err(format!("--shard: index {} outside 0..{}", idx, n));
    }
    Ok((idx, n))
}

fn parse_shard(args: &[String]) -> Result<(Option<(usize, usize)>, bool), String> {
    let mut shard = None;
    let mut head = false;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--shard" {
            let value = match args.get(i + 1) {
                Some(v) => v,
                None => return Err("--shard: value absent".to_string()),
            };
            shard = Some(parse_shard_value(value)?);
            i += 2;
        } else if args[i] == "--head" {
            head = true;
            i += 1;
        } else {
            return Err(format!("--verify: argument {} is not known", args[i]));
        }
    }
    Ok((shard, head))
}

fn spawn_serial_bridge() -> Option<std::process::Child> {
    let exe = match std::env::var("OMEGAFLOW_SERIAL_BRIDGE") {
        Ok(path) => path,
        Err(_) => "serial_bridge".to_string(),
    };
    match std::process::Command::new(&exe)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn()
    {
        Ok(child) => Some(child),
        Err(err) => {
            eprintln!("serial bridge: {exe} not started: {err} — the hardware edge stays silent");
            None
        }
    }
}

pub fn main_flow() {
    let env = Arc::new(load_env());
    {
        let args: Vec<String> = std::env::args().collect();
        if args.len() > 1 && args[1] == "--verify" {
            let dir = match args.get(2) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("--verify: directory argument absent");
                    std::process::exit(1);
                }
            };
            let (shard, head) = match parse_shard(&args[3..]) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("--verify: {}", e);
                    std::process::exit(2);
                }
            };
            ANOMALY_COLLECT.with(|c| c.set(true));
            if head {
                std::process::exit(ci_head_mode(dir, shard));
            }
            std::process::exit(ci_mode(dir, shard));
        }
        if args.len() > 1 && args[1] == "--port" {
            let input = match args.get(2) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("--port: input file argument absent");
                    std::process::exit(1);
                }
            };
            let output = match args.get(3) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("--port: output file argument absent");
                    std::process::exit(1);
                }
            };
            std::process::exit(port_mode(input, output, &env));
        }
        if args.len() > 1 && args[1] == "--learn-gate" {
            std::process::exit(gate_learn_mode());
        }
        if args.len() > 1 && args[1] == "--draft-context" {
            let path = match args.get(2) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("--draft-context: file argument absent");
                    std::process::exit(1);
                }
            };
            std::process::exit(draft_context_mode(path));
        }
        if args.len() > 1 && args[1] == "--draft" {
            let path = match args.get(2) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("--draft: file argument absent");
                    std::process::exit(1);
                }
            };
            let fetchone = args.iter().any(|a| a == "--fetchone");
            std::process::exit(draft_url_mode(path, &env, fetchone));
        }
        if args.len() > 1 && args[1] == "--urls" {
            let path = match args.get(2) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("--urls: file argument absent");
                    std::process::exit(1);
                }
            };
            let fetchone = args.iter().any(|a| a == "--fetchone");
            std::process::exit(url_probe_mode(path, &env, fetchone));
        }
        if args.len() > 1 && args[1] == "--probe" {
            let path = match args.get(2) {
                Some(s) => s.as_str(),
                None => {
                    eprintln!("--probe: file argument absent");
                    std::process::exit(1);
                }
            };
            let precise = args.iter().any(|a| a == "--precise");
            let fetchone = args.iter().any(|a| a == "--fetchone");
            let mut lat = 0.0;
            let mut lon = 0.0;
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--lat" {
                    if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<f64>().ok()) {
                        lat = v;
                        i += 1;
                    }
                } else if args[i] == "--lon"
                    && let Some(v) = args.get(i + 1).and_then(|s| s.parse::<f64>().ok())
                {
                    lon = v;
                    i += 1;
                }
                i += 1;
            }
            std::process::exit(probe_mode(path, precise, lat, lon, &env, fetchone));
        }
        if args.len() > 1 && args[1] == "--reverify" {
            std::process::exit(reverify_mode(&env));
        }
    }
    let declared_body: Option<DeclaredBody> = std::env::args().skip(1).find_map(|a| {
        let rest = a.strip_prefix("#body=")?;
        let parts: Vec<&str> = rest.split(',').collect();
        if parts.len() < 3 {
            return None;
        }
        let lat: f64 = parts[1].parse().ok()?;
        let lon: f64 = parts[2].parse().ok()?;
        let alt: Option<f64> = parts.get(3).and_then(|s| s.parse().ok());
        Some(DeclaredBody {
            body_name: parts[0].to_string(),
            lat,
            lon,
            alt,
            receiver_aperture: ReceiverAperture::new(),
        })
    });
    let parsed_aperture = std::env::args().skip(1).find_map(|a| {
        a.strip_prefix("#aperture=")
            .map(ReceiverAperture::parse_declaration)
    });
    let mut declared_body = declared_body;
    if let Some(b) = declared_body.as_mut()
        && let Some(a) = parsed_aperture
    {
        b.receiver_aperture = a;
    }
    let receiver_aperture = match declared_body.as_ref() {
        Some(b) => b.receiver_aperture.clone(),
        None => ReceiverAperture::new(),
    };
    if declared_body.is_none() {
        eprintln!(
            "native body undeclared — station samples refused (declare via #body=<body>,<lat>,<lon>,<alt>)"
        );
    }
    let loaded = load_sources();
    let refusal_ledger = Arc::new(Mutex::new(RefusalLedger::new(
        "phi/pipeline/refusal_ledger.φ",
    )));
    let (sensor_tx, sensor_rx) = mpsc::channel::<Vec<(String, f64, Option<f64>)>>();
    let consent = Arc::new(AtomicBool::new(false));
    eprintln!("record consent: silent until the operator speaks (/consent)");
    let battery_tx = sensor_tx.clone();
    thread::spawn(move || battery_ingress(battery_tx));
    let want_serial =
        std::env::var("OMEGAFLOW_SERIAL_BRIDGE").is_ok() || !serial_ports().is_empty();
    let mut serial_bridge = if want_serial {
        spawn_serial_bridge()
    } else {
        None
    };
    let serial_present = serial_bridge.is_some();
    let ble_mac = std::env::var("OMEGAFLOW_BLE_HR").ok();
    let fit_dir = std::env::var("FIT_DIR").ok();
    match select_beat_source(serial_present, ble_mac.as_deref(), fit_dir.as_deref()) {
        BeatSource::Serial => {
            eprintln!("beat source: serial — the one beat source; BLE and FIT stand silent");
            if let Some(stdout) = serial_bridge.as_mut().and_then(|child| child.stdout.take()) {
                let tx = sensor_tx.clone();
                thread::spawn(move || serial_ingress(std::io::BufReader::new(stdout), tx));
            }
        }
        BeatSource::Ble => {
            eprintln!("beat source: BLE — the one beat source; serial and FIT stand silent");
            #[cfg(unix)]
            {
                let tx = sensor_tx.clone();
                thread::spawn(move || ble_ingress(tx));
            }
        }
        BeatSource::Fit => {
            eprintln!(
                "beat source: FIT — the one beat source; serial and BLE stand silent; FIT temperature rides with it or is absent (null-echt)"
            );
            let tx = sensor_tx.clone();
            thread::spawn(move || fit_ingress(tx));
        }
        BeatSource::None => {
            eprintln!(
                "beat source: none — no serial device, no OMEGAFLOW_BLE_HR, no FIT_DIR; the beat channel stays silent"
            );
        }
    }
    #[cfg(feature = "browser_relay")]
    let port: u16 = match std::env::var("PORT").ok().and_then(|s| s.parse().ok()) {
        Some(p) => p,
        None => omegaflow::relay::PORT_CONST,
    };
    let (fetch_tx, fetch_rx) = mpsc::channel::<FetchResult>();
    #[cfg(feature = "browser_relay")]
    let (sample_tx, sample_rx) = mpsc::channel::<Vec<Sample>>();
    #[cfg(not(feature = "browser_relay"))]
    let sample_rx = mpsc::channel::<Vec<Sample>>().1;
    let (presence_tx, presence_rx) =
        mpsc::channel::<(String, f64, f64, f64, f64, f64, f64, f64, f64, f64, f64)>();
    let body_ephemerides = Arc::new(HashMap::new());
    #[cfg(feature = "browser_relay")]
    let index_html = match std::fs::read(resolve_asset("static/index.html")) {
        Ok(v) => v,
        Err(_) => {
            eprintln!("static/index.html absent — serving 0 bytes");
            Vec::new()
        }
    };
    #[cfg(feature = "browser_relay")]
    let constants_js = match std::fs::read(resolve_asset("static/constants.js")) {
        Ok(v) => v,
        Err(_) => {
            eprintln!("static/constants.js absent — browser protocol empty");
            Vec::new()
        }
    };
    let time: Arc<Mutex<Option<LeapSeconds>>> = Arc::new(Mutex::new(embedded_lsk()));
    let (solar_tx, solar_rx) = mpsc::channel::<omegaflow_membrane::machines::SolarCell>();
    let (machine_tx, machine_rx) = mpsc::channel::<omegaflow_membrane::machines::FrameBundle>();
    let solar_sources = loaded.clone();
    let solar_time = time.clone();
    thread::spawn(move || {
        omegaflow_membrane::machines::solar_harvest(solar_tx, solar_sources, solar_time)
    });
    let mut archive = Archive {
        sources: loaded,
        body_ephemerides: body_ephemerides.clone(),
        field: Arc::new(build_buffer(
            Vec::new(),
            1.0,
            body_ephemerides.clone(),
            None,
            Vec::new(),
            Vec::new(),
            None,
        )),
        presence: HashMap::new(),
        jump_epoch: None,
        prev_presence_epoch: None,
        declared_body,
        receiver_aperture,
        origins: HashMap::new(),
        pck_bodies: HashMap::new(),
        time: time.clone(),
        asteroid_samples: Vec::new(),
        star_samples: Vec::new(),
        stations: Arc::new(Mutex::new(Vec::new())),
        gestalt_surface_threads: Arc::new(Mutex::new(Vec::new())),
        curves: None,
        spectral: Vec::new(),
        volumes: Arc::new(Mutex::new(Vec::new())),
        bayestar: Arc::new(Mutex::new(None)),
        pending_channels: Vec::new(),
        fetch_durations: [0.0; FETCH_DURATION_RING],
        fetch_duration_len: 0,
        fetch_duration_idx: 0,
    };
    #[cfg(feature = "browser_relay")]
    let body_names: Arc<Vec<String>> = {
        let mut names: Vec<String> = archive
            .sources
            .iter()
            .filter(|s| s.format != "kernel_text")
            .filter_map(|s| s.body.clone())
            .collect();
        names.sort();
        names.dedup();
        Arc::new(names)
    };
    let mut radiators: Vec<Box<dyn Radiator>> = Vec::new();
    #[cfg(feature = "browser_relay")]
    let presence_relay_tx = presence_tx.clone();
    let hidden = std::env::var("OMEGAFLOW_HIDDEN").is_ok();
    let presence_slot: std::sync::Arc<std::sync::RwLock<PresenceState>> =
        std::sync::Arc::new(std::sync::RwLock::new(PresenceState::rest()));
    let diode: std::sync::Arc<std::sync::RwLock<DiodeState>> =
        std::sync::Arc::new(std::sync::RwLock::new(DiodeState {
            force_ref: [0.0; 9],
            expose_offset: EXPOSE_OFFSET_BASE,
            em_color: [0.0; 4],
        }));
    let (acoustic_tx, acoustic_rx) = mpsc::channel::<PresenceFrame>();
    let (seismic_tx, seismic_rx) = mpsc::channel::<PresenceFrame>();
    #[cfg(feature = "browser_relay")]
    let (relay_kinetic_tx, relay_kinetic_rx) = mpsc::channel::<PresenceFrame>();
    if !hidden {
        let mut kinetic: Vec<Box<dyn KineticRadiator>> = Vec::new();
        if let Some(stdin) = serial_bridge.as_mut().and_then(|child| child.stdin.take()) {
            kinetic.push(Box::new(SeismicOscillator::new(Box::new(stdin))));
        }
        thread::spawn(move || {
            while let Ok(frame) = seismic_rx.recv() {
                for s in kinetic.iter_mut() {
                    s.vibrate(&frame);
                }
            }
        });
    }
    let boot_pt = time
        .lock()
        .ok()
        .and_then(|l| l.as_ref().and_then(|l| l.system_now_tdb()));
    if let Some(pt) = boot_pt {
        let rest = PresenceState::rest();
        if let Ok(mut slot) = presence_slot.write() {
            *slot = rest;
        }
        let _ = presence_tx.send((
            "browser".to_string(),
            pt,
            0.0,
            0.0,
            0.0,
            rest.range,
            0.0,
            0.0,
            0.0,
            0.0,
            rest.grid_step,
        ));
    }
    let tone_code = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(
        omegaflow::archivar::hrv::TONE_ABSENT,
    ));
    let verdicts_path = match std::env::var("OMEGAFLOW_WEBERIN_VERDICTS") {
        Ok(path) => path,
        Err(_) => "data/weberin_verdicts.bin".to_string(),
    };
    let station_verdicts_path = match std::env::var("OMEGAFLOW_WEBERIN_VERDICTS_STATION") {
        Ok(path) => path,
        Err(_) => "data/weberin_verdicts_station.bin".to_string(),
    };
    let verdicts_shared: std::sync::Arc<std::sync::RwLock<Vec<VerdictLine>>> =
        std::sync::Arc::new(std::sync::RwLock::new(merge_verdict_lines(
            &load_weberin_verdicts_or_cdn(&verdicts_path),
            &load_weberin_verdicts_or_cdn(&station_verdicts_path),
        )));
    register_verdicts_shared(verdicts_shared.clone());
    let em_shutdown = if std::env::var("OMEGAFLOW_HEADLESS").is_ok() {
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))
    } else {
        let em = LoopRadiator::new(
            LoopCtx {
                time: time.clone(),
                consent: consent.clone(),
                tone_code: tone_code.clone(),
                acoustic_tx,
                seismic_tx,
                relay_tx: {
                    #[cfg(feature = "browser_relay")]
                    {
                        Some(relay_kinetic_tx)
                    }
                    #[cfg(not(feature = "browser_relay"))]
                    {
                        None
                    }
                },
                solar_rx,
                machine_rx,
                presence: presence_slot.clone(),
                diode: diode.clone(),
                verdicts: verdicts_shared.clone(),
            },
            omegaflow::mathematikerin::channel::channel_registry_from_sources(&archive.sources),
        );
        let em_shutdown = em.shutdown_flag();
        radiators.push(Box::new(em));
        em_shutdown
    };
    #[cfg(feature = "browser_relay")]
    {
        if !hidden {
            let weberin_verdicts: Arc<Vec<VerdictLine>> = match verdicts_shared.read() {
                Ok(v) => Arc::new((*v).clone()),
                Err(_) => Arc::new(Vec::new()),
            };
            let sr = omegaflow::relay::TcpRadiator::new(
                port,
                body_names.clone(),
                archive.field.clone(),
                index_html.clone(),
                constants_js.clone(),
                sample_tx.clone(),
                presence_relay_tx,
                relay_kinetic_rx,
                time.clone(),
                consent.clone(),
                diode.clone(),
                Arc::new(archive.sources.clone()),
                weberin_verdicts,
            );
            radiators.push(Box::new(sr));
        }
    }
    if !hidden {
        let _acoustic = AcousticOscillator::new(acoustic_rx, acoustic_sink());
    }
    radiators.push(Box::new(StderrRadiator {
        last_line: String::new(),
        interactive: std::io::stderr().is_terminal(),
    }));
    let cadence = 1.0;
    let mut gm_text: Option<String> = None;
    let mut pck_text: Option<String> = None;
    let bootstrap_running: std::sync::Arc<std::sync::atomic::AtomicBool> =
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Some(now) = system_now(&archive.time) {
        let presences = enclosure_presences(&archive.presence, &presence_slot, now);
        spawn_ephemeris_bootstrap(
            &archive.sources,
            &bootstrap_running,
            fetch_tx.clone(),
            archive.time.clone(),
            &presences,
            &archive.body_ephemerides,
        );
    }
    let mut last_bootstrap: f64 = 0.0;
    let mut tick: u64 = 0;
    let ambiguous_series = Arc::new(ambiguous_field_names(&archive.sources));
    let mut vagus = omegaflow::archivar::hrv::VagusTone::new();
    let mut nn_buf: Vec<f64> = Vec::new();
    loop {
        tick += 1;
        if em_shutdown.load(Ordering::SeqCst) {
            eprintln!("the window closed — the ω-loop ends");
            break;
        }
        while let Ok((name, pt, px, py, pz, pr, vx, vy, vz, tt, gs)) = presence_rx.try_recv() {
            if name == "browser" {
                let prev_t = archive.prev_presence_epoch;
                if let (Some(prev_t), Some(&(_, opx, opy, opz, _, ovx, ovy, ovz, _, _))) =
                    (prev_t, archive.presence.get("browser"))
                    && jump_residual_breached(
                        [px, py, pz],
                        [opx, opy, opz],
                        [ovx, ovy, ovz],
                        [vx, vy, vz],
                        pt - prev_t,
                    )
                {
                    archive.jump_epoch = Some(pt);
                }
                archive.prev_presence_epoch = Some(pt);
                if let Ok(mut slot) = presence_slot.write() {
                    slot.p = [px, py, pz];
                    slot.v = [vx, vy, vz];
                    if gs.is_finite() && gs > 0.0 {
                        slot.grid_step = gs;
                    }
                    slot.range = pr;
                    slot.t_thrust = tt;
                }
            }
            archive
                .presence
                .insert(name, (pt, px, py, pz, pr, vx, vy, vz, tt, gs));
        }
        let now = match system_now(&archive.time) {
            Some(t) => t,
            None => {
                thread::sleep(std::time::Duration::from_secs_f64(cadence));
                continue;
            }
        };
        for i in 0..archive.sources.len() {
            if archive.sources[i].format != "kernel_text" {
                continue;
            }
            let Some(kernel_body) = archive.sources[i].body.clone() else {
                continue;
            };
            let url = archive.sources[i].url.clone();
            let ttl = archive.sources[i].ttl;
            let cache_path = content_cache(&format!("omegaflow_kernel_{kernel_body}.txt"));
            if !cache_fresh(&cache_path, ttl) {
                let Some(text) = fetch_one(&url, None, &[], ttl, Some(now)) else {
                    continue;
                };
                if std::fs::write(&cache_path, text.as_bytes()).is_err() {
                    continue;
                }
            }
            let Ok(text) = std::fs::read_to_string(&cache_path) else {
                continue;
            };
            match kernel_body.as_str() {
                "gm_de440" => gm_text = Some(text),
                "pck00010" | "geophysical" => {
                    pck_text = Some(match pck_text {
                        Some(prev) => prev + "\n" + &text,
                        None => text,
                    });
                }
                "naif0012" => {
                    if let Some(l) = omegaflow::lsk::parse(&text)
                        && let Ok(mut guard) = archive.time.lock()
                    {
                        *guard = Some(l);
                    }
                }
                _ => {}
            }
            archive.pck_bodies = omegaflow::pck::parse(gm_text.as_deref(), pck_text.as_deref());
        }
        let lsk = match leap_seconds(&archive.time) {
            Some(l) => l,
            None => {
                eprintln!(
                    "the time base is absent — the process refuses to fabricate a dead field"
                );
                thread::sleep(std::time::Duration::from_secs_f64(cadence));
                continue;
            }
        };
        let wall_entered = match lsk.system_now_tdb() {
            Some(t) => t,
            None => {
                thread::sleep(std::time::Duration::from_secs_f64(cadence));
                continue;
            }
        };
        if tick & 63 == 0 {
            let mut missing_ttl: Option<f64> = None;
            for s in &archive.sources {
                if s.format != "ephemeris_binary" && s.format != "orbit_bin" {
                    continue;
                }
                let Some(body) = &s.body else {
                    continue;
                };
                let tmp_path = content_cache(&format!("omegaflow_eph_{body}.bin"));
                if cache_fresh(&tmp_path, s.ttl)
                    || archive
                        .body_ephemerides
                        .get(body)
                        .map(|e| e.props.is_some() || e.orbit.is_some())
                        .unwrap_or(false)
                {
                    continue;
                }
                missing_ttl = Some(s.ttl as f64);
                break;
            }
            if let Some(ttl) = missing_ttl
                && now - last_bootstrap >= ttl / (PHI * PHI)
            {
                last_bootstrap = now;
                let presences: Vec<PresenceSample> =
                    enclosure_presences(&archive.presence, &presence_slot, now);
                spawn_ephemeris_bootstrap(
                    &archive.sources,
                    &bootstrap_running,
                    fetch_tx.clone(),
                    archive.time.clone(),
                    &presences,
                    &archive.body_ephemerides,
                );
            }
        }
        let mut fetched_samples: Vec<Sample> = Vec::new();
        {
            let mut still_pending: Vec<(Channel, FieldConfig, u32)> = Vec::new();
            for (channel, sensor, idx) in archive.pending_channels.drain(..) {
                if sensor.tau_src == omegaflow::archivar::types::TauSource::Pending {
                    continue;
                }
                let src = &archive.sources[idx as usize];
                let (kernel, channel_ref) = sensor.model_binding();
                match anchor(
                    &channel,
                    &sensor,
                    src.ttl as f64,
                    kernel,
                    channel_ref,
                    src.advection(),
                    Some(idx),
                    Some(&src.frame()),
                    None,
                    &archive.body_ephemerides,
                ) {
                    Some(sample) => fetched_samples.push(sample),
                    None => still_pending.push((channel, sensor, idx)),
                }
            }
            if !still_pending.is_empty() && std::io::stderr().is_terminal() {
                eprintln!(
                    "{} channels waiting for body ephemerides — anchored on arrival",
                    still_pending.len()
                );
            }
            archive.pending_channels = still_pending;
        }
        let mut dropped_channels: Vec<(Channel, FieldConfig, u32)> = Vec::new();
        while let Ok(res) = fetch_rx.try_recv() {
            let st = archive
                .origins
                .entry(res.source_idx as u32)
                .or_insert(OriginState {
                    fetched: now,
                    started: now,
                    prev_epoch: now,
                    prev_abs: [0.0, 0.0, 0.0],
                    prev_motion: None,
                    resid_ema: 0.0,
                    has_prev: false,
                    failures: 0,
                    in_flight: false,
                });
            let fetch_duration = now - st.started;
            settle_fetch(st, res.fetch_ok, now);
            if fetch_duration.is_finite() && fetch_duration > 0.0 {
                record_fetch_duration(
                    &mut archive.fetch_durations,
                    &mut archive.fetch_duration_len,
                    &mut archive.fetch_duration_idx,
                    fetch_duration,
                );
            }
            if let Some((name, eph)) = res.eph_update {
                let mut eph_map = (*archive.body_ephemerides).clone();
                eph_map.insert(name, eph);
                archive.body_ephemerides = Arc::new(eph_map);
            }
            if !res.asteroid_samples.is_empty() {
                archive.asteroid_samples = res.asteroid_samples.into_iter().map(Arc::new).collect();
            }
            if !res.star_samples.is_empty() {
                archive.star_samples = res.star_samples.into_iter().map(Arc::new).collect();
            }
            if let Some(curves) = res.curves {
                archive.curves = Some(curves);
            }
            if let Some(hash) = res.spectral {
                archive.spectral.retain(|h| h.name != hash.name);
                archive.spectral.push(hash);
            }
            let src = &archive.sources[res.source_idx];
            let _ = machine_tx.send((src.frame().clone(), src.model_kind, res.channels.clone()));
            for (channel, sensor) in &res.channels {
                let track_origin = matches!(channel.position, Position::Source)
                    || matches!(channel.position, Position::StateVector { track: true, .. });
                if let Some(mut sample) = anchor(
                    channel,
                    sensor,
                    src.ttl as f64,
                    sensor.model_binding().0,
                    sensor.model_binding().1,
                    src.advection(),
                    Some(res.source_idx as u32),
                    Some(&src.frame()),
                    if track_origin {
                        archive.origins.get_mut(&(res.source_idx as u32))
                    } else {
                        None
                    },
                    &archive.body_ephemerides,
                ) {
                    if let Some(age) = res.sample_ttl_override {
                        sample.ttl = age;
                    }
                    fetched_samples.push(sample);
                } else {
                    let eph_missing = match &channel.position {
                        Position::Surface { body_name, .. }
                        | Position::SurfaceFlow { body_name, .. }
                        | Position::Barycenter { body_name, .. } => archive
                            .body_ephemerides
                            .get(body_name.as_str())
                            .and_then(|e| e.props.as_ref())
                            .is_none(),
                        Position::Source => match &src.frame() {
                            Frame::Surface { body_name, .. }
                            | Frame::Barycenter { body_name, .. } => archive
                                .body_ephemerides
                                .get(body_name.as_str())
                                .and_then(|e| e.props.as_ref())
                                .is_none(),
                            Frame::Manifest => false,
                        },
                        Position::StateVector { .. } => false,
                        Position::Electrode { .. } => false,
                    };
                    if eph_missing
                        && sensor.tau_src != omegaflow::archivar::types::TauSource::Pending
                    {
                        dropped_channels.push((
                            channel.clone(),
                            sensor.clone(),
                            res.source_idx as u32,
                        ));
                    }
                }
            }
        }
        archive.pending_channels.extend(dropped_channels);
        while let Ok(samples) = sample_rx.try_recv() {
            for sample in &samples {
                feed_beat_to_hrv(
                    sample.name.as_str(),
                    sample.val,
                    &mut nn_buf,
                    &mut vagus,
                    &tone_code,
                );
            }
            fetched_samples.extend(samples);
        }
        while let Ok(samples) = sensor_rx.try_recv() {
            for (name, value, _tau) in &samples {
                feed_beat_to_hrv(name, *value, &mut nn_buf, &mut vagus, &tone_code);
            }
            if !consent.load(Ordering::SeqCst) {
                continue;
            }
            let Some(declared_body) = archive.declared_body.clone() else {
                continue;
            };
            for (name, value, tau) in samples {
                let Some(bs) = sensor_config(&name) else {
                    continue;
                };
                let effective_tau = match tau {
                    Some(wire_tau) if wire_tau > 0.0 => wire_tau,
                    Some(_) => continue,
                    None => match bs.tau {
                        Some(t) if t > 0.0 => t,
                        _ => continue,
                    },
                };
                if !value.is_finite() {
                    continue;
                }
                let fc = FieldConfig {
                    key: bs.key.clone(),
                    name: bs.key.clone(),
                    band_id: None,
                    tau: effective_tau,
                    tau_src: omegaflow::archivar::types::TauSource::Measured,
                    unit: bs.unit.clone(),
                    freq: 0.0,
                    bin_width: 0.0,
                    fold: None,
                    aperture: Aperture::None,
                };
                let channel = Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch: now,
                    station_code: None,
                    position: Position::Surface {
                        body_name: declared_body.body_name.clone(),
                        lat: declared_body.lat,
                        lon: declared_body.lon,
                        alt: match declared_body.alt {
                            Some(a) => a,
                            None => {
                                eprintln!(
                                    "sensor alt undeclared — samples refused (declare #body=<body>,<lat>,<lon>,<alt>)"
                                );
                                continue;
                            }
                        },
                    },
                    name: fc.name.clone(),
                    value,
                };
                if let Some(sample) = anchor(
                    &channel,
                    &fc,
                    bs.ttl,
                    Some(bs.kernel),
                    Some(bs.channel_ref),
                    omegaflow::archivar::SLOT_ABSENT,
                    None,
                    None,
                    None,
                    &archive.body_ephemerides,
                ) {
                    fetched_samples.push(sample);
                }
            }
        }
        let median_fetch =
            median_fetch_duration(&archive.fetch_durations, archive.fetch_duration_len);
        for i in 0..archive.sources.len() {
            let origin = i as u32;
            if !origin_stale(
                &archive.origins,
                origin,
                archive.sources[i].ttl,
                now,
                archive.jump_epoch,
            ) {
                continue;
            }
            if archive.sources[i].format == "kernel_text" {
                continue;
            }
            if archive.sources[i].format == "reference" {
                continue;
            }
            if archive.origins.values().filter(|o| o.in_flight).count() >= FETCH_BUDGET {
                break;
            }
            if archive.sources[i].format == "ephemeris_binary"
                || archive.sources[i].format == "orbit_bin"
            {
                let src_idx = i;
                let src_clone = archive.sources[i].clone();
                let tmp_path = match &src_clone.body {
                    Some(b) => content_cache(&format!("omegaflow_eph_{b}.bin")),
                    None => continue,
                };
                let Some(body) = src_clone.body.as_deref() else {
                    continue;
                };
                let presences: Vec<PresenceSample> =
                    enclosure_presences(&archive.presence, &presence_slot, now);
                let in_hull = match archive.body_ephemerides.get(body) {
                    Some(eph) => match (body_record_epoch(eph), eph.props.as_ref()) {
                        (Some(t_r), Some(props)) => {
                            match body_barycenter_position(body, t_r, &archive.body_ephemerides) {
                                Some(pos) => body_in_enclosure(&presences, props, pos, t_r, now),
                                None => false,
                            }
                        }
                        _ => false,
                    },
                    None => false,
                };
                if !in_hull {
                    continue;
                }
                if cache_fresh(&tmp_path, src_clone.ttl) {
                    begin_fetch(&mut archive.origins, i as u32, now);
                    let ftx = fetch_tx.clone();
                    let lsk_c = lsk.clone();
                    let now_c = now;
                    let tmp_path_c = tmp_path.clone();
                    thread::spawn(move || {
                        if let ExtractResult::WithEphemeris(_, eph) =
                            extract(&src_clone, &tmp_path_c, now_c, &lsk_c)
                        {
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: src_clone.body.clone().map(|b| (b, *eph)),
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                        } else {
                            eprintln!(
                                "ephemeris {}: extract void — cache dropped, refetch next bootstrap",
                                src_clone.body.as_deref().unwrap_or("?")
                            );
                            let _ = std::fs::remove_file(&tmp_path_c);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                        }
                    });
                }
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "ephemeris_inpop"
                    | "ephemeris_epm"
                    | "ephemeris_de440"
                    | "ephemeris_de442"
                    | "ephemeris_noe4"
            ) {
                let src_idx = i;
                let src_clone = archive.sources[i].clone();
                let Some(body) = ephemeris_edition_body(&src_clone.url, &src_clone.format) else {
                    continue;
                };
                let tmp_path =
                    content_cache(&format!("omegaflow_eph_{}", source_name(&src_clone.url)));
                let presences: Vec<PresenceSample> =
                    enclosure_presences(&archive.presence, &presence_slot, now);
                let in_hull = match archive.body_ephemerides.get(&body) {
                    Some(eph) => match (body_record_epoch(eph), eph.props.as_ref()) {
                        (Some(t_r), Some(props)) => {
                            match body_barycenter_position(&body, t_r, &archive.body_ephemerides) {
                                Some(pos) => body_in_enclosure(&presences, props, pos, t_r, now),
                                None => false,
                            }
                        }
                        _ => false,
                    },
                    None => false,
                };
                if !in_hull {
                    continue;
                }
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let lsk_c = lsk.clone();
                let now_c = now;
                let tmp_path_c = tmp_path.clone();
                thread::spawn(move || {
                    if !cache_fresh(&tmp_path_c, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!("ephemeris {}: fetch void — retry in ttl/PHI·2ⁿ", body);
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: None,
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: false,
                                    sample_ttl_override: None,
                                });
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path_c, &bytes).is_err() {
                            eprintln!("ephemeris {}: write void — retry in ttl/PHI", body);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    }
                    if let ExtractResult::WithEphemeris(_, eph) =
                        extract(&src_clone, &tmp_path_c, now_c, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: Some((body, *eph)),
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!(
                            "ephemeris {}: extract void — cache dropped, refetch next pass",
                            body
                        );
                        let _ = std::fs::remove_file(&tmp_path_c);
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    }
                });
                continue;
            }
            if archive.sources[i].format == "catalog_dastcom" {
                let url = archive.sources[i].url.clone();
                let presences: Vec<PresenceSample> =
                    enclosure_presences(&archive.presence, &presence_slot, now);
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let src_ttl = src_clone.ttl;
                let now_c = now;
                thread::spawn(move || {
                    let name = url.rsplit('/').next().unwrap_or("catalog").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_catalog_{name}"));
                    let mut fetched = true;
                    if !cache_fresh(&tmp_path, src_ttl) {
                        fetched = match fetch_raw_bytes(&url) {
                            Some(bytes) => std::fs::write(&tmp_path, &bytes).is_ok(),
                            None => false,
                        };
                    }
                    if !fetched {
                        eprintln!(
                            "catalog {}: fetch void — the catalog stays absent, retry in ttl/PHI·2ⁿ",
                            url
                        );
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: false,
                            sample_ttl_override: None,
                        });
                        return;
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("catalog {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    let samples: Vec<Sample> = build_asteroid_samples(&bytes, src_ttl)
                        .into_iter()
                        .filter(|s| catalog_sample_in_enclosure(&presences, s, now_c))
                        .collect();
                    eprintln!("\r\x1b[Kcatalog_dastcom: {} samples", samples.len());
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: samples,
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "netcdf" || archive.sources[i].format == "mtg_li" {
                let Some((x, y, z)) = raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                ) else {
                    continue;
                };
                let src_clone = archive.sources[i].clone();
                let url = render_source_url(
                    &src_clone,
                    RenderCtx {
                        x,
                        y,
                        z,
                        tdb: now,
                        r: 0.0,
                        eph: &archive.body_ephemerides,
                        lsk: &lsk,
                    },
                    &env,
                );
                let Some(url) = url else {
                    continue;
                };
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src_clone.ttl;
                let fmt_c = src_clone.format.clone();
                let lsk_c = lsk.clone();
                let body_radius = archive
                    .body_ephemerides
                    .get(frame_body_name(&src_clone.frame()).as_str())
                    .and_then(|e| e.props.as_ref())
                    .map(|p| p.radius_m);
                let presences: Vec<PresenceSample> = archive.presence.values().cloned().collect();
                let eph_arc = archive.body_ephemerides.clone();
                let receiver_aperture = archive.receiver_aperture.clone();
                thread::spawn(move || {
                    let name = url.rsplit('/').next().unwrap_or("netcdf").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_netcdf_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt_c, url);
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: None,
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: false,
                                    sample_ttl_override: None,
                                });
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt_c, url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt_c, url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    let q = ChannelQuery {
                        lsk: &lsk_c,
                        now,
                        presences: &presences,
                        body_radius,
                        eph: &eph_arc,
                        receiver_aperture: &receiver_aperture,
                    };
                    let channels = if src_clone.format == "mtg_li" {
                        mtg_li::build_channels(&src_clone, &bytes, &q)
                    } else {
                        build_netcdf_channels(&src_clone, &bytes, &q)
                    };
                    eprintln!("\r\x1b[K{} {}: {} samples", fmt_c, name, channels.len());
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "opendap" {
                if raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let src_clone = archive.sources[i].clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                let body_radius = archive
                    .body_ephemerides
                    .get(frame_body_name(&src_clone.frame()).as_str())
                    .and_then(|e| e.props.as_ref())
                    .map(|p| p.radius_m);
                let presences: Vec<PresenceSample> = archive.presence.values().cloned().collect();
                let eph_arc = archive.body_ephemerides.clone();
                let receiver_aperture = archive.receiver_aperture.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let url = src_clone.url.clone();
                    let base = match [".dds", ".das", ".dods"]
                        .iter()
                        .find(|s| url.ends_with(**s))
                    {
                        Some(s) => url[..url.len() - s.len()].to_string(),
                        None => url.clone(),
                    };
                    let name = base.rsplit('/').next().unwrap_or("opendap").to_string();
                    let dds_url = format!("{base}.dds");
                    let das_url = format!("{base}.das");
                    let dods_url = format!("{base}.dods");
                    let dds = match fetch_raw(&dds_url, None, &[]) {
                        Some(b) => b,
                        None => {
                            eprintln!("opendap {}: dds fetch void — retry in ttl/PHI·2ⁿ", dds_url);
                            let _ = ftx.send(empty(false));
                            return;
                        }
                    };
                    let das_doc = match fetch_raw(&das_url, None, &[]) {
                        Some(b) => b,
                        None => {
                            eprintln!(
                                "opendap {}: das_doc fetch void — retry in ttl/PHI·2ⁿ",
                                das_url
                            );
                            let _ = ftx.send(empty(false));
                            return;
                        }
                    };
                    let dods = match fetch_raw_bytes(&dods_url) {
                        Some(b) => b,
                        None => {
                            eprintln!(
                                "opendap {}: dods fetch void — retry in ttl/PHI·2ⁿ",
                                dods_url
                            );
                            let _ = ftx.send(empty(false));
                            return;
                        }
                    };
                    let file = match opendap::decode(&dds, &das_doc, &dods) {
                        Ok(f) => f,
                        Err(note) => {
                            eprintln!("opendap {}: {:?}", base, note);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let q = ChannelQuery {
                        lsk: &lsk_c,
                        now,
                        presences: &presences,
                        body_radius,
                        eph: &eph_arc,
                        receiver_aperture: &receiver_aperture,
                    };
                    let channels = build_opendap_channels(&src_clone, &file, &q);
                    eprintln!("\r\x1b[Kopendap {}: {} samples", name, channels.len());
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            let fmt = archive.sources[i].format.clone();
            if fmt == "finals" || fmt == "ionex" || fmt == "rinex" {
                let src_clone = archive.sources[i].clone();
                let base_ctx = RenderCtx {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    tdb: now,
                    r: 0.0,
                    eph: &archive.body_ephemerides,
                    lsk: &lsk,
                };
                let urls: Vec<String> = if fmt == "ionex" {
                    (1..=7)
                        .filter_map(|back| {
                            render_source_url(
                                &src_clone,
                                RenderCtx {
                                    tdb: now - back as f64 * 86400.0,
                                    ..base_ctx
                                },
                                &env,
                            )
                        })
                        .collect()
                } else {
                    match render_source_url(&src_clone, base_ctx, &env) {
                        Some(u) => vec![u],
                        None => continue,
                    }
                };
                if urls.is_empty() {
                    continue;
                }
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                let now_c = now;
                let e = env.clone();
                let eph_c = archive.body_ephemerides.clone();
                thread::spawn(move || {
                    let fetched: Option<(String, Vec<u8>)> = if fmt == "rinex" || fmt == "ionex" {
                        let mut headers = render_headers(&src_clone.headers, &e);
                        for (k, v) in &mut headers {
                            if k.eq_ignore_ascii_case("authorization") && !v.contains(' ') {
                                *v = format!("Bearer {v}");
                            }
                        }
                        let mut got = None;
                        for u in &urls {
                            if let Some(b) = fetch_raw_bytes_post(u, None, &headers) {
                                got = Some((u.clone(), b));
                                break;
                            }
                        }
                        got
                    } else {
                        fetch_raw_bytes(&urls[0]).map(|b| (urls[0].clone(), b))
                    };
                    let (used_url, mut bytes) = match fetched {
                        Some((u, b)) => (u, b),
                        None => {
                            eprintln!("{} {:?}: fetch void — retry in ttl/PHI·2ⁿ", fmt, urls);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: false,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    if (fmt == "rinex" || fmt == "ionex") && bytes.starts_with(&[0x1f, 0x8b]) {
                        let Some(gz) = gunzip(&bytes) else {
                            eprintln!("{} {}: gzip stays unreadable — pending", fmt, used_url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: false,
                                sample_ttl_override: None,
                            });
                            return;
                        };
                        bytes = gz;
                    }
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let channels = match fmt.as_str() {
                        "ionex" => ionex::build_channels(&src_clone, &text, now_c, &lsk_c),
                        "rinex" => build_rinex_channels(&src_clone, &text, now_c, &lsk_c, &eph_c),
                        _ => build_finals_channels(&src_clone, &text, now_c, &lsk_c),
                    };
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "alerce" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let cap = src_clone.fanout_cap as usize;
                let delay = src_clone.fanout_delay;
                thread::spawn(move || {
                    let channels = build_alerce_channels(&src_clone, cap, delay);
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "catalog_tycho" {
                let url = archive.sources[i].url.clone();
                let presences: Vec<PresenceSample> =
                    enclosure_presences(&archive.presence, &presence_slot, now);
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let src_ttl = src_clone.ttl;
                let now_c = now;
                thread::spawn(move || {
                    let name = url.rsplit('/').next().unwrap_or("stars").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_catalog_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "catalog_tycho {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    url
                                );
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: None,
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: false,
                                    sample_ttl_override: None,
                                });
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("catalog_tycho {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("catalog_tycho {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    let star_samples: Vec<Sample> =
                        build_star_samples(&bytes, src_clone.catalog_epoch)
                            .into_iter()
                            .filter(|s| catalog_sample_in_enclosure(&presences, s, now_c))
                            .collect();
                    eprintln!("\r\x1b[Kcatalog_tycho: {} stars", star_samples.len());
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples,
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "spectral" {
                if raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let src = archive.sources[i].clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let url = src.url.clone();
                    let name = url.rsplit('/').next().unwrap_or("spectra").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_spectral_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("spectral {}: fetch void — retry in ttl/PHI·2ⁿ", url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("spectral {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("spectral {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let (epoch, bins) = match std::str::from_utf8(&bytes)
                        .ok()
                        .and_then(omegaflow::spectral::parse_spectral_csv)
                    {
                        Some(x) => x,
                        None => {
                            eprintln!(
                                "spectral {}: table reads void — {} B carry no spectra CSV contract",
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let motion = match &src.frame() {
                        Frame::Surface {
                            body_name,
                            lat,
                            lon,
                            alt,
                        } => {
                            let Some(alt) = *alt else {
                                eprintln!(
                                    "spectral {}: frame carries no measured alt — the bin stays unmanifested",
                                    url
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            };
                            Motion::Surface {
                                body_name: body_name.clone(),
                                lat: *lat,
                                lon: *lon,
                                alt,
                            }
                        }
                        Frame::Barycenter { body_name, scale } => Motion::Barycenter {
                            body_name: body_name.clone(),
                            scale: *scale,
                        },
                        Frame::Manifest => {
                            eprintln!(
                                "spectral {}: frameless — the block declares no position",
                                url
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let field = match src.extracts.first() {
                        Some(Extract::Field(fc)) => fc.clone(),
                        _ => {
                            eprintln!(
                                "spectral {}: field undeclared — the block carries no field line",
                                url
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let hash = SpectralHash {
                        name: field.name.clone(),
                        motion,
                        epoch,
                        ttl: src_ttl as f64,
                        tau: field.tau,
                        kernel_id: field
                            .model_binding()
                            .0
                            .map(|k| k as f64)
                            .unwrap_or(SLOT_ABSENT),
                        channel_ref: field
                            .model_binding()
                            .1
                            .map(|c| c as f64)
                            .unwrap_or(SLOT_ABSENT),
                        absorption: src
                            .medium
                            .as_ref()
                            .and_then(|m| m.absorption_measured())
                            .unwrap_or(SLOT_ABSENT),
                        advection: src.advection(),
                        redshift: 0.0,
                        z_kind: 0,
                        bins,
                    };
                    eprintln!(
                        "\r\x1b[Kspectral {}: {} bins, epoch_tdb {}",
                        field.name,
                        hash.bins.len(),
                        hash.epoch
                    );
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: Some(hash),
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "xp_spectra" {
                if raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let src = archive.sources[i].clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let url = src.url.clone();
                    let name = url.rsplit('/').next().unwrap_or("xp_spectra").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_xp_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("xp_spectra {}: fetch void — retry in ttl/PHI·2ⁿ", url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("xp_spectra {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("xp_spectra {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let text = String::from_utf8_lossy(&bytes);
                    let (epoch, stars) = match omegaflow::spectral::parse_xp_spectra_csv(&text) {
                        Some(x) => x,
                        None => {
                            eprintln!(
                                "xp_spectra {}: CSV reads void — {} B carry no xp_spectra CSV contract",
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let field = match src.extracts.first() {
                        Some(Extract::Field(fc)) => fc.clone(),
                        _ => {
                            eprintln!(
                                "xp_spectra {}: field undeclared — the block carries no field line",
                                url
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let mut sent = 0usize;
                    for star in stars {
                        if star.plx_mas <= 0.0 {
                            continue;
                        }
                        let rec = Arc::new(StarRec {
                            ra_deg: star.ra,
                            dec_deg: star.dec,
                            pm_ra_masyr: 0.0,
                            pm_de_masyr: 0.0,
                            plx_mas: star.plx_mas,
                            flux: 0.0,
                            mag: 0.0,
                            tau: 0.0,
                            color_index: 0.0,
                            rv_m_s: 0.0,
                            sigma_plx_mas: None,
                            sigma_pm_ra_masyr: None,
                            sigma_pm_de_masyr: None,
                        });
                        let hash = SpectralHash {
                            name: format!("gaia_xp.{}", star.source_id),
                            motion: Motion::Spherical { rec },
                            epoch,
                            ttl: src_ttl as f64,
                            tau: field.tau,
                            kernel_id: field
                                .model_binding()
                                .0
                                .map(|k| k as f64)
                                .unwrap_or(SLOT_ABSENT),
                            channel_ref: field
                                .model_binding()
                                .1
                                .map(|c| c as f64)
                                .unwrap_or(SLOT_ABSENT),
                            absorption: src
                                .medium
                                .as_ref()
                                .and_then(|m| m.absorption_measured())
                                .unwrap_or(SLOT_ABSENT),
                            advection: src.advection(),
                            redshift: 0.0,
                            z_kind: 0,
                            bins: star.bins,
                        };
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: Some(hash),
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                        sent += 1;
                    }
                    eprintln!("\r\x1b[Kxp_spectra {}: {} stars sent", url, sent);
                });
                continue;
            }
            if archive.sources[i].format == "emtf_impedance" {
                if raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let src = archive.sources[i].clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let url = src.url.clone();
                    let name = url
                        .rsplit('/')
                        .next()
                        .unwrap_or("emtf_impedance")
                        .to_string();
                    let tmp_path = content_cache(&format!("omegaflow_emtf_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "emtf_impedance {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    url
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("emtf_impedance {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("emtf_impedance {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let bin = match omegaflow::archivar::emtf::parse_xml(&bytes) {
                        Some(b) => b,
                        None => {
                            eprintln!(
                                "emtf_impedance {}: xml reads void — {} B carry no emtf_impedance contract",
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let epoch = match lsk_c.unix_to_tdb(bin.epoch_unix) {
                        Some(t) => t,
                        None => {
                            eprintln!(
                                "emtf_impedance {}: epoch {} unix carries no TDB — the measurement stays unmanifested",
                                url, bin.epoch_unix
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let motion = match &src.frame() {
                        Frame::Surface {
                            body_name,
                            lat,
                            lon,
                            alt,
                        } => {
                            let Some(alt) = *alt else {
                                eprintln!(
                                    "emtf_impedance {}: frame carries no measured alt — the measurement stays unmanifested",
                                    url
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            };
                            Motion::Surface {
                                body_name: body_name.clone(),
                                lat: *lat,
                                lon: *lon,
                                alt,
                            }
                        }
                        Frame::Barycenter { body_name, scale } => Motion::Barycenter {
                            body_name: body_name.clone(),
                            scale: *scale,
                        },
                        Frame::Manifest => {
                            eprintln!(
                                "emtf_impedance {}: frameless — the block declares no position",
                                url
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let fields: Vec<FieldConfig> = src
                        .extracts
                        .iter()
                        .filter_map(|e| match e {
                            Extract::Field(fc) => Some(fc.clone()),
                            _ => None,
                        })
                        .collect();
                    if fields.is_empty() {
                        eprintln!(
                            "emtf_impedance {}: field undeclared — the block carries no field line",
                            url
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let mut sent = 0usize;
                    for comp in 0..omegaflow::archivar::emtf::COMPONENT_COUNT {
                        let Some(component) =
                            omegaflow::archivar::emtf::component_name(comp as u32)
                        else {
                            continue;
                        };
                        let field = match fields
                            .iter()
                            .find(|f| f.key.eq_ignore_ascii_case(component))
                        {
                            Some(fc) => fc.clone(),
                            None => {
                                eprintln!(
                                    "emtf_impedance {}: {} carries no field line",
                                    url, component
                                );
                                continue;
                            }
                        };
                        let bins = omegaflow::archivar::emtf::component_bins(&bin, comp);
                        if bins.is_empty() {
                            continue;
                        }
                        let hash = SpectralHash {
                            name: component.to_string(),
                            motion: motion.clone(),
                            epoch,
                            ttl: src_ttl as f64,
                            tau: field.tau,
                            kernel_id: field
                                .model_binding()
                                .0
                                .map(|k| k as f64)
                                .unwrap_or(SLOT_ABSENT),
                            channel_ref: field
                                .model_binding()
                                .1
                                .map(|c| c as f64)
                                .unwrap_or(SLOT_ABSENT),
                            absorption: src
                                .medium
                                .as_ref()
                                .and_then(|m| m.absorption_measured())
                                .unwrap_or(SLOT_ABSENT),
                            advection: src.advection(),
                            redshift: 0.0,
                            z_kind: 0,
                            bins,
                        };
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: Some(hash),
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                        sent += 1;
                    }
                    eprintln!("\r\x1b[Kemtf_impedance {}: {} components sent", url, sent);
                });
                continue;
            }
            if archive.sources[i].format == "jwst_spectra" {
                if raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let src = archive.sources[i].clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let url = src.url.clone();
                    let name = url.rsplit('/').next().unwrap_or("jwst_spectra").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_jwst_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("jwst_spectra {}: fetch void — retry in ttl/PHI·2ⁿ", url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("jwst_spectra {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("jwst_spectra {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let specs = match omegaflow::jwst::parse_jwst_source(&bytes) {
                        Some(s) => s,
                        None => {
                            eprintln!(
                                "jwst_spectra {}: raw reads void — {} B carry no CSV/FITS spectra contract",
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let field = match src.extracts.first() {
                        Some(Extract::Field(fc)) => fc.clone(),
                        _ => {
                            eprintln!(
                                "jwst_spectra {}: field undeclared — the block carries no field line",
                                url
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    if specs.is_empty() {
                        eprintln!("jwst_spectra {}: source carries no records", url);
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let total = specs.len();
                    let anchor = match &src.frame() {
                        Frame::Surface {
                            body_name,
                            lat,
                            lon,
                            alt,
                        } => {
                            let Some(alt) = *alt else {
                                eprintln!(
                                    "jwst_spectra {}: frame carries no measured alt — the records stay unmanifested",
                                    url
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            };
                            Some(Motion::Surface {
                                body_name: body_name.clone(),
                                lat: *lat,
                                lon: *lon,
                                alt,
                            })
                        }
                        Frame::Barycenter { body_name, scale } => Some(Motion::Barycenter {
                            body_name: body_name.clone(),
                            scale: *scale,
                        }),
                        Frame::Manifest => None,
                    };
                    let mut named_skips = 0usize;
                    for spec in specs {
                        let rec = Arc::new(StarRec {
                            ra_deg: spec.ra_deg,
                            dec_deg: spec.dec_deg,
                            pm_ra_masyr: 0.0,
                            pm_de_masyr: 0.0,
                            plx_mas: spec.plx_mas,
                            flux: 0.0,
                            mag: 0.0,
                            tau: 0.0,
                            color_index: 0.0,
                            rv_m_s: 0.0,
                            sigma_plx_mas: None,
                            sigma_pm_ra_masyr: None,
                            sigma_pm_de_masyr: None,
                        });
                        let motion = match jwst_spectrum_motion(rec, anchor.as_ref()) {
                            Some(motion) => motion,
                            None => {
                                named_skips += 1;
                                continue;
                            }
                        };
                        let hash_name = format!("jwst_spectra.flux.{}.{}", spec.host, spec.obs_id);
                        let hash = SpectralHash {
                            name: hash_name,
                            motion,
                            epoch: spec.epoch_tdb,
                            ttl: src_ttl as f64,
                            tau: field.tau,
                            kernel_id: field
                                .model_binding()
                                .0
                                .map(|k| k as f64)
                                .unwrap_or(SLOT_ABSENT),
                            channel_ref: field
                                .model_binding()
                                .1
                                .map(|c| c as f64)
                                .unwrap_or(SLOT_ABSENT),
                            absorption: src
                                .medium
                                .as_ref()
                                .and_then(|m| m.absorption_measured())
                                .unwrap_or(SLOT_ABSENT),
                            advection: src.advection(),
                            redshift: spec.redshift,
                            z_kind: spec.z_kind,
                            bins: spec.bins,
                        };
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: Some(hash),
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    }
                    eprintln!(
                        "\r\x1b[Kjwst_spectra {}: {} records sent, {} without parallax named",
                        url,
                        total.saturating_sub(named_skips),
                        named_skips
                    );
                    if named_skips == total {
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "lightcurve" {
                if raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let url = archive.sources[i].url.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = archive.sources[i].ttl;
                thread::spawn(move || {
                    let name = url.rsplit('/').next().unwrap_or("curves").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_catalog_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("lightcurve {}: fetch void — retry in ttl/PHI·2ⁿ", url);
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: None,
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: false,
                                    sample_ttl_override: None,
                                });
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("lightcurve {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("lightcurve {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    let curves = build_curve_set(&bytes);
                    eprintln!("\r\x1b[Klightcurve: {} stars", curves.stars.len());
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: Some(Arc::new(curves)),
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "bl_narrowband" {
                if raw_presence_gate(
                    i,
                    &archive.sources,
                    &archive.presence,
                    PresenceGateCtx {
                        slot: &presence_slot,
                        body_ephemerides: &archive.body_ephemerides,
                        now,
                        median_fetch,
                        refusal_ledger: &refusal_ledger,
                    },
                )
                .is_none()
                {
                    continue;
                }
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url
                        .rsplit('/')
                        .next()
                        .unwrap_or("bl_narrowband")
                        .to_string();
                    let tmp_path = content_cache(&format!("omegaflow_bl_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let events = match omegaflow::bl_narrowband::parse_bin(&bytes) {
                        Some(e) => e,
                        None => {
                            eprintln!(
                                "{} {}: bin reads void — {} B carry no BLN1 contract",
                                fmt,
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let field = match src.extracts.first() {
                        Some(Extract::Field(fc)) => fc.clone(),
                        _ => {
                            eprintln!(
                                "{} {}: field undeclared — the block carries no field line",
                                fmt, url
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let mut channels = Vec::with_capacity(events.len());
                    for ev in events {
                        channels.push((
                            Channel {
                                z: 0.0,
                                freq: ev.freq_hz,
                                bin_width: ev.bin_width_hz,
                                epoch: ev.epoch_tdb,
                                station_code: None,
                                position: Position::Source,
                                name: field.name.clone(),
                                value: ev.val,
                            },
                            field.clone(),
                        ));
                    }
                    eprintln!(
                        "\r\x1b[K{} {}: {} line oscillators",
                        fmt,
                        source_name(&url),
                        channels.len()
                    );
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "rpw_efield"
                    | "gsfc_ssi"
                    | "sorce_ascii"
                    | "sorce_sim"
                    | "timed_see_spwx"
                    | "imp8_mag_hr"
                    | "helios_merged"
                    | "amanda_7yr"
                    | "sk_atm_bins"
                    | "goes_xrs"
                    | "cdaweb_tec"
                    | "cdaweb_roti"
                    | "impc_roti"
                    | "swpc_radio_bursts"
                    | "galileo_ionocal"
                    | "goes16_mag"
                    | "poes19_meped"
                    | "themis_mag"
                    | "wdc_ae"
                    | "substorm"
                    | "bpa_gic"
                    | "superdarn_cpcp"
                    | "superdarn_cpcp_nc"
                    | "supermag_index"
                    | "swpc_efield"
                    | "usgs_geomag_efield"
                    | "ssusi_aurora"
                    | "carisma_mag"
                    | "swarm_fac"
                    | "ampere_fac"
                    | "dmsp16_ssj"
                    | "pcn"
                    | "oe417"
                    | "intermagnet_dbdt"
                    | "omni2_serie"
                    | "omni2_serie_daily"
                    | "omni_hro"
                    | "mitdb"
                    | "circor"
                    | "ltmm"
                    | "noaa_ccor"
                    | "celestrak_eop"
                    | "gk2a_ami"
                    | "goes_abi"
                    | "atdf"
                    | "himawari_hsd"
                    | "maxi"
                    | "voyager_saturn"
                    | "cors_rinex"
                    | "drs_fits"
                    | "emm_exi_l2a"
                    | "demeter_isl"
                    | "masie_ice_extent"
                    | "kcdc_kascade"
                    | "kasi"
                    | "wqp_result"
                    | "eea_noise"
                    | "gaia_rrl"
                    | "juno_odf"
                    | "juno_ocru_odf"
                    | "magellan_odf"
                    | "mgs_odf"
                    | "mro_odf"
                    | "odyssey_odf"
                    | "messenger_odf"
                    | "mars_express_odf"
                    | "rosetta_odf"
                    | "viking_text"
                    | "viking_grav"
                    | "vex_odf"
                    | "galileo_odf"
                    | "dawn_odf"
                    | "pioneer10_odf"
                    | "pioneer11_odf"
                    | "odf_serie"
                    | "voyager_odr"
                    | "voyager1_merged"
                    | "voyager2_merged"
                    | "voyager_occlt"
                    | "pds3_ring_occ"
                    | "pds3_fixed_width"
                    | "pds4_fixed_width"
                    | "pds3_binary"
                    | "pds4_binary"
                    | "pds4_fits"
                    | "pds4_img"
                    | "fink_cutout"
                    | "pradan_ch2"
                    | "pds3_img"
                    | "hapi_csv"
                    | "hips_png"
                    | "gras_2c"
                    | "galileo_odr"
                    | "flac"
                    | "bidsleep"
                    | "fits_velocity"
                    | "cassini_tnf"
                    | "cassini_rsr"
                    | "maven_tnf"
                    | "mariner_occlt"
                    | "dart_tnf"
                    | "messenger_tnf"
                    | "ulysses_atdf"
                    | "ulysses_atdf_x"
                    | "gll_rss_atdf"
                    | "gll_rss_atdf_x"
                    | "ams02_spec"
                    | "lro_trk"
                    | "hamqsl_solar"
                    | "dsn_snapshot"
                    | "usgs_comcat_m45"
                    | "quake_ptevent"
                    | "f107"
                    | "goes_euvs"
                    | "aia"
                    | "eve"
                    | "agrav"
                    | "fermi_4lac"
                    | "fdsn_event"
                    | "pds4_acs_nir"
                    | "vlf_awesome"
                    | "ucar_fpi"
                    | "vnrd"
                    | "gfc"
            ) {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                let ambiguous_series = Arc::clone(&ambiguous_series);
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("series").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_series_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let lower_url = url.to_ascii_lowercase();
                    if fmt == "pds3_ring_occ" && lower_url.ends_with(".lbl") {
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let (records, names) = if fmt == "pds4_binary"
                        && (lower_url.ends_with(".2cl")
                            || lower_url.ends_with(".2cl/content")
                            || lower_url.ends_with(".2c")
                            || lower_url.ends_with(".2c/content"))
                    {
                        let is_label =
                            lower_url.ends_with(".2cl") || lower_url.ends_with(".2cl/content");
                        let marker = if is_label { ".2cl" } else { ".2c" };
                        let idx = match lower_url.find(marker) {
                            Some(i) => i,
                            None => {
                                let _ = ftx.send(empty(true));
                                return;
                            }
                        };
                        let pair_url = if is_label {
                            format!("{}.2C{}", &url[..idx], &url[idx + 4..])
                        } else {
                            format!("{}.2CL{}", &url[..idx], &url[idx + 3..])
                        };
                        let (label_owned, dat_owned) = if is_label {
                            (
                                bytes.clone(),
                                match fetch_raw_bytes(&pair_url) {
                                    Some(b) => b,
                                    None => {
                                        eprintln!(
                                            "{} {}: data fetch void ({}) — retry in ttl/PHI·2ⁿ",
                                            fmt, url, pair_url
                                        );
                                        let _ = ftx.send(empty(false));
                                        return;
                                    }
                                },
                            )
                        } else {
                            (
                                match fetch_raw_bytes(&pair_url) {
                                    Some(b) => b,
                                    None => {
                                        eprintln!(
                                            "{} {}: label fetch void ({}) — retry in ttl/PHI·2ⁿ",
                                            fmt, url, pair_url
                                        );
                                        let _ = ftx.send(empty(false));
                                        return;
                                    }
                                },
                                bytes.clone(),
                            )
                        };
                        let label_text = match std::str::from_utf8(&label_owned) {
                            Ok(t) => t,
                            Err(_) => {
                                eprintln!(
                                    "{} {}: label carries no UTF-8 — the raw series stays unread",
                                    fmt, pair_url
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            }
                        };
                        let data_url = if is_label { pair_url } else { url.clone() };
                        let table = match omegaflow::archivar::pds4_binary::parse_raw(
                            &dat_owned, label_text,
                        ) {
                            Some(t) => t,
                            None => {
                                eprintln!(
                                    "{} {}: raw PDS4 binary table reads void — {} B carry no measured row",
                                    fmt,
                                    data_url,
                                    dat_owned.len()
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            }
                        };
                        let text = omegaflow::archivar::pds4_binary::write_table(&table);
                        match series_named("pds4_binary", text.as_bytes()) {
                            Some(ns) => (ns.rows, ns.names),
                            None => {
                                eprintln!(
                                    "{} {}: raw PDS4 binary table carries no series row",
                                    fmt, data_url
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            }
                        }
                    } else if fmt == "pds3_ring_occ" && lower_url.ends_with(".dat") {
                        let label_url = format!("{}.LBL", &url[..url.len() - 4]);
                        let label_bytes = match fetch_raw_bytes(&label_url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "{} {}: label fetch void ({}) — retry in ttl/PHI·2ⁿ",
                                    fmt, url, label_url
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        let label_text = match std::str::from_utf8(&label_bytes) {
                            Ok(t) => t,
                            Err(_) => {
                                eprintln!(
                                    "{} {}: label carries no UTF-8 — the raw series stays unread",
                                    fmt, label_url
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            }
                        };
                        match omegaflow::archivar::pds3_ring_occ::parse_series_raw(
                            &bytes, label_text,
                        ) {
                            Some(recs) => {
                                let rows: Vec<omegaflow::archivar::extract::SeriesRow> = recs
                                    .into_iter()
                                    .map(|(t, value, comp)| {
                                        omegaflow::archivar::extract::SeriesRow {
                                            t,
                                            value,
                                            comp,
                                            freq: omegaflow::archivar::spectral::SPECTRAL_NO_BAND,
                                            bin_width:
                                                omegaflow::archivar::spectral::SPECTRAL_NO_BAND,
                                        }
                                    })
                                    .collect();
                                (rows, Vec::new())
                            }
                            None => {
                                eprintln!(
                                    "{} {}: raw PDS3 DAT/LBL reads void — {} B carry no measured signal pair",
                                    fmt,
                                    url,
                                    bytes.len()
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            }
                        }
                    } else {
                        match series_named(&fmt, &bytes) {
                            Some(ns) => (ns.rows, ns.names),
                            None => match series_rows(&fmt, &bytes) {
                                Some(r) => (r, Vec::new()),
                                None => {
                                    eprintln!(
                                        "{} {}: raw reads void — {} B carry no {} contract",
                                        fmt,
                                        url,
                                        bytes.len(),
                                        fmt
                                    );
                                    let _ = ftx.send(empty(true));
                                    return;
                                }
                            },
                        }
                    };
                    let mut fields: Vec<FieldConfig> = src
                        .extracts
                        .iter()
                        .filter_map(|e| match e {
                            Extract::Field(fc) => Some(fc.clone()),
                            _ => None,
                        })
                        .collect();
                    if fields.is_empty() {
                        fields = series_declared_fields(&fmt, &names, src_ttl as f64);
                    }
                    if fields.is_empty() {
                        eprintln!(
                            "{} {}: field undeclared — the block carries no field line",
                            fmt, url
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let key_qualified_names: HashSet<&str> = fields
                        .iter()
                        .filter(|fc| {
                            ambiguous_series.contains(&(fc.name.clone(), src.station_code.clone()))
                        })
                        .map(|fc| fc.name.as_str())
                        .collect();
                    let mut channels = Vec::with_capacity(records.len());
                    let mut unjoined: std::collections::BTreeSet<u32> =
                        std::collections::BTreeSet::new();
                    for row in records {
                        if !row.value.is_finite() {
                            continue;
                        }
                        let Some(name) = series_field_name(&fmt, row.comp, &names) else {
                            if unjoined.insert(row.comp) {
                                eprintln!(
                                    "{} {}: column {} carries no field line",
                                    fmt,
                                    source_name(&url),
                                    row.comp
                                );
                            }
                            continue;
                        };
                        let Some(fc) = fields.iter().find(|fc| field_line_matches(fc, name)) else {
                            if unjoined.insert(row.comp) {
                                eprintln!(
                                    "{} {}: column {} ({}) carries no field line",
                                    fmt,
                                    source_name(&url),
                                    row.comp,
                                    name
                                );
                            }
                            continue;
                        };
                        channels.push((
                            Channel {
                                z: 0.0,
                                freq: row.freq,
                                bin_width: row.bin_width,
                                epoch: row.t,
                                station_code: src.station_code.clone(),
                                position: Position::Source,
                                name: series_channel_name(
                                    &fc.name,
                                    &fc.key,
                                    src.station_code.as_deref(),
                                    key_qualified_names.contains(fc.name.as_str()),
                                ),
                                value: row.value,
                            },
                            fc.clone(),
                        ));
                    }
                    eprintln!(
                        "\r\x1b[K{} {}: {} oscillators",
                        fmt,
                        source_name(&url),
                        channels.len()
                    );
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "openneuro_pd_eeg" | "openneuro_brainvision" | "openneuro_eeg" | "openneuro_snirf"
            ) {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("openneuro").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_openneuro_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    if fmt == "openneuro_snirf" {
                        let Some(bin) = omegaflow::snirf::parse_bin(&bytes) else {
                            eprintln!(
                                "{} {}: bin reads void — {} B carry no SNIR contract",
                                fmt,
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        };
                        eprintln!(
                            "\r\x1b[K{} {}: {} channels × {} samples over {} wavelengths — parses (no field lines: optode positions carry no body frame)",
                            fmt,
                            source_name(&url),
                            bin.nchan,
                            bin.pnts,
                            bin.nwavelengths
                        );
                        let _ = ftx.send(empty(true));
                    } else {
                        let parsed = if fmt == "openneuro_eeg" {
                            omegaflow::archivar::openneuro_eeg::parse_raw(&bytes)
                        } else {
                            omegaflow::archivar::openneuro_eeg::parse_bin(&bytes)
                        };
                        let Some(bin) = parsed else {
                            eprintln!(
                                "{} {}: bin reads void — {} B carry no EEGB contract",
                                fmt,
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        };
                        let position = match &src.frame() {
                            Frame::Surface {
                                body_name,
                                lat,
                                lon,
                                alt,
                            } => {
                                let Some(alt) = *alt else {
                                    eprintln!(
                                        "{} {}: frame carries no measured alt — the bin stays unmanifested",
                                        fmt,
                                        source_name(&url)
                                    );
                                    let _ = ftx.send(empty(true));
                                    return;
                                };
                                Position::Surface {
                                    body_name: body_name.clone(),
                                    lat: *lat,
                                    lon: *lon,
                                    alt,
                                }
                            }
                            Frame::Barycenter { body_name, scale } => Position::Barycenter {
                                body_name: body_name.clone(),
                                scale: *scale,
                            },
                            Frame::Manifest => Position::Source,
                        };
                        let channels = omegaflow::archivar::openneuro_eeg::emit_channels(
                            &bin,
                            &position,
                            now,
                            src_ttl as f64,
                        );
                        eprintln!(
                            "\r\x1b[K{} {}: {} electrodes × {} samples × {} trials — {} channels emitted at the source anchor (every sample; read epoch, no recorded start time)",
                            fmt,
                            source_name(&url),
                            bin.nbchan,
                            bin.pnts,
                            bin.trials,
                            channels.len()
                        );
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    }
                });
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "ieeg_edf" | "tuh_eeg" | "nsrr_psg"
            ) {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("edf").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_edf_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let Some(header) = omegaflow::archivar::edf::parse_edf(&bytes) else {
                        eprintln!(
                            "{} {}: {} B carry no EDF/EDF+ header",
                            fmt,
                            source_name(&url),
                            bytes.len()
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    };
                    let position = match &src.frame() {
                        Frame::Surface {
                            body_name,
                            lat,
                            lon,
                            alt,
                        } => {
                            let Some(alt) = *alt else {
                                eprintln!(
                                    "{} {}: frame carries no measured alt — the records stay unmanifested",
                                    fmt,
                                    source_name(&url)
                                );
                                let _ = ftx.send(empty(true));
                                return;
                            };
                            Position::Surface {
                                body_name: body_name.clone(),
                                lat: *lat,
                                lon: *lon,
                                alt,
                            }
                        }
                        Frame::Barycenter { body_name, scale } => Position::Barycenter {
                            body_name: body_name.clone(),
                            scale: *scale,
                        },
                        Frame::Manifest => Position::Source,
                    };
                    let channels = omegaflow::archivar::extract::edf_emit_channels(
                        &bytes,
                        &position,
                        now,
                        src_ttl as f64,
                    );
                    eprintln!(
                        "\r\x1b[K{} {}: {} signals × {:.3} s records — {} channels emitted at the source anchor (every sample; voltages → electric/V, other units skipped by name)",
                        fmt,
                        source_name(&url),
                        header.signals.len(),
                        header.record_duration_s,
                        channels.len()
                    );
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "catalog_mpcorb"
                    | "catalog_dcom5"
                    | "catalog_des_y6"
                    | "catalog_ossos"
                    | "catalog_gaia_sso"
                    | "mpcobs"
                    | "apdb"
                    | "solar_system_bodies"
                    | "tar_zst"
            ) {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("catalog").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_catalog_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let Some(n) = verify_records(&fmt, &bytes) else {
                        eprintln!(
                            "{} {}: bin reads void — {} B carry no {} contract",
                            fmt,
                            url,
                            bytes.len(),
                            fmt
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    };
                    eprintln!(
                        "\r\x1b[K{} {}: {} records verified (no field lines: the layout carries no radiative or gravitational scalar)",
                        fmt,
                        source_name(&url),
                        n
                    );
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "astrometry_series" {
                let url = archive.sources[i].url.clone();
                let src_ttl = archive.sources[i].ttl;
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("astrometry").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_astrometry_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "astrometry_series {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    url
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("astrometry_series {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("astrometry_series {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    match astrometry_series::parse_bin(&bytes) {
                        Some(series) => {
                            let samples: usize = series.iter().map(|s| s.samples.len()).sum();
                            let wdir = omegaflow::mathematikerin::s2::astrometry_witness_dir();
                            let mut key = String::with_capacity(name.len());
                            for ch in name.chars() {
                                if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_'
                                {
                                    key.push(ch);
                                } else {
                                    key.push('_');
                                }
                            }
                            let witness_held = std::fs::create_dir_all(&wdir).is_ok()
                                && std::fs::write(wdir.join(format!("{key}.ast1")), &bytes).is_ok();
                            eprintln!(
                                "\r\x1b[Kastrometry_series {}: {} direction series, {} samples emitted as S² direction witness (moving RA/Dec rests on the sphere, no scalar Channel slot in the 26×f64 wire){}",
                                source_name(&url),
                                series.len(),
                                samples,
                                if witness_held {
                                    ""
                                } else {
                                    " — witness write void, held in the content cache"
                                }
                            );
                        }
                        None => {
                            eprintln!(
                                "astrometry_series {}: bin reads void — {} B carry no AST1 contract",
                                url,
                                bytes.len()
                            );
                        }
                    }
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "spk" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let presences: Vec<PresenceSample> =
                    enclosure_presences(&archive.presence, &presence_slot, now);
                let in_hull = match src.body.as_deref() {
                    Some(body) => match archive.body_ephemerides.get(body) {
                        Some(eph) => match (body_record_epoch(eph), eph.props.as_ref()) {
                            (Some(t_r), Some(props)) => {
                                match body_barycenter_position(body, t_r, &archive.body_ephemerides)
                                {
                                    Some(pos) => {
                                        body_in_enclosure(&presences, props, pos, t_r, now)
                                    }
                                    None => false,
                                }
                            }
                            _ => false,
                        },
                        None => false,
                    },
                    None => false,
                };
                if !in_hull {
                    continue;
                }
                let pck_bodies = archive.pck_bodies.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("spk").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_spk_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("spk {}: fetch void — retry in ttl/PHI·2ⁿ", url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("spk {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let Ok(spk) = omegaflow::bsp_reader::spk::SpkFile::open(&tmp_path) else {
                        eprintln!("spk {}: kernel reads void — retry in ttl/PHI", url);
                        let _ = ftx.send(empty(true));
                        return;
                    };
                    let table = omegaflow::ephemeris::body_table();
                    let mut targets = HashSet::new();
                    let mut bodies = 0usize;
                    for seg in spk.segments() {
                        if !targets.insert(seg.target) {
                            continue;
                        }
                        let Some(body) = table.get(&seg.target) else {
                            continue;
                        };
                        let Some(pck_body) =
                            pck_bodies.get(&omegaflow::ephemeris::pck_id_of(seg.target))
                        else {
                            eprintln!(
                                "spk {}: {} pending (teil_datensatz) — PCK body {} not present",
                                source_name(&url),
                                body.name,
                                omegaflow::ephemeris::pck_id_of(seg.target)
                            );
                            continue;
                        };
                        let props =
                            omegaflow::archivar::spk_ephemeris::body_properties_from_pck(pck_body);
                        if props.is_none() {
                            eprintln!(
                                "spk {}: {} pending (teil_datensatz) — PCK properties/orientation not present",
                                source_name(&url),
                                body.name
                            );
                        }
                        match omegaflow::archivar::spk_ephemeris::body_ephemeris_from_spk(
                            &tmp_path, &spk, seg.target, props,
                        ) {
                            Ok(eph) => {
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: Some((body.name.clone(), eph)),
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: true,
                                    sample_ttl_override: None,
                                });
                                bodies += 1;
                            }
                            Err(reason) => {
                                eprintln!("spk {}: {} {}", source_name(&url), body.name, reason);
                            }
                        }
                    }
                    eprintln!(
                        "\r\x1b[Kspk {}: {} body line(s) loaded from raw records",
                        source_name(&url),
                        bodies
                    );
                });
                continue;
            }
            if archive.sources[i].format == "gebco_bathymetry" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                let body_name = frame_body_name(&src.frame());
                let held = archive.stations.clone();
                let gestalt_held = archive.gestalt_surface_threads.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("gebco").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_series_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let recs = match omegaflow::geo::parse_gbco(&bytes) {
                        Some(r) => r,
                        None => {
                            eprintln!(
                                "{} {}: bin reads void — {} B carry no GBCO depth-thread contract",
                                fmt,
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    if body_name.is_empty() {
                        eprintln!("{} {}: frame body absent — depth threads unheld", fmt, url);
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let threads = gbco_threads(&body_name, &recs);
                    let gestalt = gestalt_surface_threads(&recs, &body_name);
                    eprintln!(
                        "\r\x1b[K{} {}: {} depth threads held as stations (no field radiation)",
                        fmt,
                        url,
                        threads.len()
                    );
                    eprint!("{}", station_view(&threads));
                    eprintln!(
                        "{} {}: {} gestalt surface threads held for projection (no field radiation)",
                        fmt,
                        url,
                        gestalt.len()
                    );
                    if let Ok(mut held) = gestalt_held.lock() {
                        *held = gestalt;
                    }
                    if let Ok(mut held) = held.lock() {
                        *held = threads;
                    }
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "slab2_depth" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                let body_name = frame_body_name(&src.frame());
                let held = archive.stations.clone();
                let gestalt_held = archive.gestalt_surface_threads.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("slab2").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_series_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let recs = match omegaflow::geo::parse_slab2(&bytes) {
                        Some(r) => r,
                        None => {
                            eprintln!(
                                "{} {}: bin reads void — {} B carry no SLB2 depth-thread contract",
                                fmt,
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    if body_name.is_empty() {
                        eprintln!("{} {}: frame body absent — depth threads unheld", fmt, url);
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let threads = gbco_threads(&body_name, &recs);
                    let gestalt = gestalt_surface_threads(&recs, &body_name);
                    eprintln!(
                        "\r\x1b[K{} {}: {} depth threads held as stations (no field radiation)",
                        fmt,
                        url,
                        threads.len()
                    );
                    eprint!("{}", station_view(&threads));
                    eprintln!(
                        "{} {}: {} gestalt surface threads held for projection (no field radiation)",
                        fmt,
                        url,
                        gestalt.len()
                    );
                    if let Ok(mut held) = gestalt_held.lock() {
                        *held = gestalt;
                    }
                    if let Ok(mut held) = held.lock() {
                        *held = threads;
                    }
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "gmrt_bathymetry" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                let body_name = frame_body_name(&src.frame());
                let held = archive.stations.clone();
                let gestalt_held = archive.gestalt_surface_threads.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("gmrt").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_series_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let recs = match omegaflow::geo::parse_geotiff_elevation(&bytes) {
                        Some(r) => r,
                        None => {
                            eprintln!(
                                "{} {}: raw GeoTIFF reads void — {} B carry no float32 elevation grid",
                                fmt,
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    if body_name.is_empty() {
                        eprintln!(
                            "{} {}: frame body absent — elevation threads unheld",
                            fmt, url
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let threads = gbco_threads(&body_name, &recs);
                    let gestalt = gestalt_surface_threads(&recs, &body_name);
                    eprintln!(
                        "\r\x1b[K{} {}: {} elevation threads held as stations (no field radiation)",
                        fmt,
                        url,
                        threads.len()
                    );
                    eprint!("{}", station_view(&threads));
                    eprintln!(
                        "{} {}: {} gestalt surface threads held for projection (no field radiation)",
                        fmt,
                        url,
                        gestalt.len()
                    );
                    if let Ok(mut held) = gestalt_held.lock() {
                        *held = gestalt;
                    }
                    if let Ok(mut held) = held.lock() {
                        *held = threads;
                    }
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "bayestar" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                let held = archive.bayestar.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("bayestar").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_bayestar_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let Some(map) = omegaflow::archivar::bayestar::load_map(&bytes) else {
                        eprintln!(
                            "{} {}: bayestar-bin reads void — {} B carry no map contract",
                            fmt,
                            url,
                            bytes.len()
                        );
                        let _ = ftx.send(empty(false));
                        return;
                    };
                    if let Ok(mut slot) = held.lock() {
                        *slot = Some(Arc::new(map));
                    }
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "volume" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                let held = archive.volumes.clone();
                let vol_frame_body = Some(frame_body_name(&src.frame())).filter(|s| !s.is_empty());
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("volume").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_volume_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let parsed_volume = if bytes.starts_with(b"SIMPLE") {
                        omegaflow::archivar::volume::Volume::parse_fits(&bytes)
                    } else {
                        omegaflow::archivar::volume::Volume::read_bin(&bytes)
                    };
                    let Some(mut volume) = parsed_volume else {
                        eprintln!(
                            "{} {}: volume reads void — {} B carry no grid contract",
                            fmt,
                            url,
                            bytes.len()
                        );
                        let _ = ftx.send(empty(false));
                        return;
                    };
                    volume.frame_body = vol_frame_body;
                    if let Ok(mut held) = held.lock() {
                        held.retain(|(n, _)| n != &name);
                        held.push((name, volume));
                    }
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "volume_netcdf" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                let held = archive.volumes.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url
                        .rsplit('/')
                        .next()
                        .unwrap_or("volume_netcdf")
                        .to_string();
                    let tmp_path = content_cache(&format!("omegaflow_volume_netcdf_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let Some((name, volume)) =
                        omegaflow::archivar::channels::build_netcdf4_volume(&src, &bytes)
                    else {
                        eprintln!(
                            "{} {}: netcdf4 volume reads void — {} B carry no grid contract",
                            fmt,
                            url,
                            bytes.len()
                        );
                        let _ = ftx.send(empty(false));
                        return;
                    };
                    if let Ok(mut held) = held.lock() {
                        held.retain(|(n, _)| n != &name);
                        held.push((name, volume));
                    }
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "bgr_infrasound"
                    | "noaa_nrs_psd"
                    | "superdarn_fitacf"
                    | "superdarn_rawacf"
                    | "argo_bgc"
                    | "fdsn_waveform"
                    | "ceein_infrasound"
                    | "fmi_gic"
                    | "fmi_gic_1min"
                    | "fmi_image_mag"
                    | "igets"
                    | "hinet"
                    | "iss_lis"
                    | "lis_otd"
                    | "trmm_lis"
                    | "glm_l1b"
                    | "glm_l2"
                    | "supermag_1m"
                    | "iaga_text"
                    | "noaa_ghcn_d"
                    | "noaa_gsod"
                    | "noaa_isd"
                    | "noaa_wod"
                    | "cosmic_ro"
                    | "us_crn_hourly"
                    | "copernicus_cdm_obs"
                    | "gdp_drifter"
                    | "hfrnet_rtv"
                    | "emodnet_hfr"
                    | "toar_surface_o3"
                    | "ogimet_synop"
                    | "nohrsc_snowfall"
                    | "gosat_tanso3"
                    | "esacci_sst_l4_cdr3"
                    | "ersstv5_nino34"
                    | "cses_efd"
                    | "cses_hpm"
                    | "cses_scm"
                    | "black_marble_vnp46a3_nightlight"
                    | "ghsl_built_s"
                    | "epa_aqs_pm25"
                    | "osm_nodes"
                    | "eionet_cdr"
                    | "eaglei_outage"
                    | "grid_outage_event"
                    | "hadisst_sst"
                    | "kpvt_synoptic_grid"
                    | "mwo_mag_mp"
                    | "mwo_mag_dp"
                    | "kyoto_pressure"
                    | "opensensemap_temperatur"
                    | "ooi_pco2"
            ) {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                let receiver_aperture = archive.receiver_aperture.clone();
                let body_radius = archive
                    .body_ephemerides
                    .get(frame_body_name(&src.frame()).as_str())
                    .and_then(|e| e.props.as_ref())
                    .map(|p| p.radius_m);
                let presences: Vec<PresenceSample> = archive.presence.values().cloned().collect();
                let eph_arc = archive.body_ephemerides.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("series").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_series_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let records = match geo_series_parse_bin(&fmt, &bytes) {
                        Some(r) => r,
                        None => {
                            eprintln!(
                                "{} {}: bin reads void — {} B carry no {} geo contract",
                                fmt,
                                url,
                                bytes.len(),
                                fmt
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let fields: Vec<FieldConfig> = src
                        .extracts
                        .iter()
                        .filter_map(|e| match e {
                            Extract::Field(fc) => Some(fc.clone()),
                            _ => None,
                        })
                        .collect();
                    if fields.is_empty() {
                        eprintln!(
                            "{} {}: field undeclared — the block carries no field line",
                            fmt, url
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let body_name = frame_body_name(&src.frame());
                    let body_medium = eph_arc
                        .get(body_name.as_str())
                        .and_then(|e| e.medium.as_ref());
                    let mut channels = Vec::new();
                    for r in records {
                        let Some(name) = geo_series_component_key(&fmt, r.comp) else {
                            continue;
                        };
                        let Some(fc) = fields.iter().find(|fc| fc.name == name) else {
                            continue;
                        };
                        let motion = Motion::Surface {
                            body_name: body_name.clone(),
                            lat: r.lat,
                            lon: r.lon,
                            alt: r.alt,
                        };
                        let mut keep = true;
                        if let Some((anchor_vmax, anchor_amax, _)) =
                            law_bounds(&motion, r.t, 0.0, &eph_arc)
                        {
                            keep = record_in_enclosure(
                                &presences,
                                body_fixed_to_icrs(&body_name, r.lat, r.lon, r.alt, r.t, &eph_arc),
                                r.t,
                                now,
                                EnclosureField {
                                    config: fc,
                                    medium: body_medium,
                                    body_radius,
                                    receiver_aperture: receiver_aperture
                                        .for_channel(field_physics(&fc.key).1, fc.aperture),
                                    channel_ref: field_physics(&fc.key).1,
                                    advection: src.advection(),
                                },
                                AnchorEnvelope {
                                    vmax: anchor_vmax,
                                    amax: anchor_amax,
                                    pad: 0.0,
                                    ttl: src_ttl as f64,
                                },
                            );
                        }
                        if !keep {
                            continue;
                        }
                        channels.push((
                            Channel {
                                z: 0.0,
                                freq: r.freq,
                                bin_width: r.bin_width,
                                epoch: r.t,
                                station_code: None,
                                position: Position::Surface {
                                    body_name: body_name.clone(),
                                    lat: r.lat,
                                    lon: r.lon,
                                    alt: r.alt,
                                },
                                name: fc.name.clone(),
                                value: r.val,
                            },
                            fc.clone(),
                        ));
                    }
                    eprintln!(
                        "\r\x1b[K{} {}: {} oscillators",
                        fmt,
                        source_name(&url),
                        channels.len()
                    );
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "wind_waves" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                let fmt = archive.sources[i].format.clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                let receiver_aperture = archive.receiver_aperture.clone();
                let body_radius = archive
                    .body_ephemerides
                    .get(frame_body_name(&src.frame()).as_str())
                    .and_then(|e| e.props.as_ref())
                    .map(|p| p.radius_m);
                let presences: Vec<PresenceSample> = archive.presence.values().cloned().collect();
                let eph_arc = archive.body_ephemerides.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("wind_waves").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_series_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{} {}: fetch void — retry in ttl/PHI·2ⁿ", fmt, url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{} {}: write void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("{} {}: read void — retry in ttl/PHI", fmt, url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let records = match omegaflow::wind::parse_tsv(&bytes) {
                        Some(r) => r,
                        None => {
                            eprintln!(
                                "{} {}: table reads void — {} B carry no wind_waves TSV contract",
                                fmt,
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let fields: Vec<FieldConfig> = src
                        .extracts
                        .iter()
                        .filter_map(|e| match e {
                            Extract::Field(fc) => Some(fc.clone()),
                            _ => None,
                        })
                        .collect();
                    if fields.is_empty() {
                        eprintln!(
                            "{} {}: field undeclared — the block carries no field line",
                            fmt, url
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let body_name = frame_body_name(&src.frame());
                    let body_medium = eph_arc
                        .get(body_name.as_str())
                        .and_then(|e| e.medium.as_ref());
                    let mut channels = Vec::new();
                    for (t, freq, binw, val, recv) in records {
                        let name = format!(
                            "wind_waves_{}",
                            omegaflow::wind::receiver_name(recv).to_lowercase()
                        );
                        let Some(fc) = fields.iter().find(|fc| fc.name == name) else {
                            continue;
                        };
                        let mut keep = true;
                        if let Some(motion) = frame_motion(&src.frame(), None, None, t, &eph_arc)
                            && let Some((anchor_vmax, anchor_amax, _)) =
                                law_bounds(&motion, t, 0.0, &eph_arc)
                        {
                            keep = record_in_enclosure(
                                &presences,
                                motion.at(t, t, &eph_arc),
                                t,
                                now,
                                EnclosureField {
                                    config: fc,
                                    medium: body_medium,
                                    body_radius,
                                    receiver_aperture: receiver_aperture
                                        .for_channel(field_physics(&fc.key).1, fc.aperture),
                                    channel_ref: field_physics(&fc.key).1,
                                    advection: src.advection(),
                                },
                                AnchorEnvelope {
                                    vmax: anchor_vmax,
                                    amax: anchor_amax,
                                    pad: 0.0,
                                    ttl: src_ttl as f64,
                                },
                            );
                        }
                        if !keep {
                            continue;
                        }
                        channels.push((
                            Channel {
                                z: 0.0,
                                freq,
                                bin_width: binw,
                                epoch: t,
                                station_code: None,
                                position: Position::Source,
                                name: fc.name.clone(),
                                value: val,
                            },
                            fc.clone(),
                        ));
                    }
                    eprintln!(
                        "\r\x1b[K{} {}: {} oscillators",
                        fmt,
                        source_name(&url),
                        channels.len()
                    );
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "gong_modes" {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("gong").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_gong_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!("gong {}: fetch void — retry in ttl/PHI·2ⁿ", url);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("gong {}: write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let bytes = match std::fs::read(&tmp_path) {
                        Ok(b) => b,
                        Err(_) => {
                            eprintln!("gong {}: read void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let modes = match omegaflow::gong::parse_tsv(&bytes) {
                        Some(m) => m,
                        None => {
                            eprintln!(
                                "gong {}: table reads void — {} B carry no gong_modes TSV contract",
                                url,
                                bytes.len()
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let fields: Vec<FieldConfig> = src
                        .extracts
                        .iter()
                        .filter_map(|e| match e {
                            Extract::Field(fc) => Some(fc.clone()),
                            _ => None,
                        })
                        .collect();
                    let Some(fc) = fields.first().cloned() else {
                        eprintln!(
                            "gong {}: field undeclared — the block carries no field line",
                            url
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    };
                    let mut channels = Vec::with_capacity(modes.len());
                    for (_, _, t, rms) in modes {
                        channels.push((
                            Channel {
                                z: 0.0,
                                freq: 0.0,
                                bin_width: 0.0,
                                epoch: t,
                                station_code: None,
                                position: Position::Source,
                                name: fc.name.clone(),
                                value: rms,
                            },
                            fc.clone(),
                        ));
                    }
                    eprintln!("\r\x1b[Kgong {}: {} modes", url, channels.len());
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if archive.sources[i].format == "csv_zip" || archive.sources[i].format == "igra_zip" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let eph_arc = archive.body_ephemerides.clone();
                let e = env.clone();
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let url = match render_source_url(
                        &src_clone,
                        RenderCtx {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            tdb: now,
                            r: 0.0,
                            eph: &eph_arc,
                            lsk: &lsk_c,
                        },
                        &e,
                    ) {
                        Some(u) => u,
                        None => {
                            eprintln!(
                                "{} {}: url render void — retry in ttl/PHI",
                                src_clone.format, src_idx
                            );
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    let tmp_path =
                        content_cache(&format!("omegaflow_{}_{}.zip", src_clone.format, src_idx));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let headers = render_headers(&src_clone.headers, &e);
                        let body = render_source_body(
                            &src_clone,
                            RenderCtx {
                                x: 0.0,
                                y: 0.0,
                                z: 0.0,
                                tdb: now,
                                r: 0.0,
                                eph: &eph_arc,
                                lsk: &lsk_c,
                            },
                        )
                        .map(|b| resolve_secret(&b, &e));
                        let bytes = match fetch_raw_bytes_post(&url, body.as_deref(), &headers) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "{} {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_clone.format, src_idx
                                );
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: None,
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: false,
                                    sample_ttl_override: None,
                                });
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!(
                                "{} {}: write void — retry in ttl/PHI",
                                src_clone.format, src_idx
                            );
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!(
                            "{} {}: extract void — retry in ttl/PHI",
                            src_clone.format, src_idx
                        );
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    }
                });
                continue;
            }
            if archive.sources[i].format == "csv_gz" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let eph_arc = archive.body_ephemerides.clone();
                let e = env.clone();
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let url = match render_source_url(
                        &src_clone,
                        RenderCtx {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            tdb: now,
                            r: 0.0,
                            eph: &eph_arc,
                            lsk: &lsk_c,
                        },
                        &e,
                    ) {
                        Some(u) => u,
                        None => {
                            eprintln!("csv_gz {}: url render void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let tmp_path = content_cache(&format!("omegaflow_csv_gz_{src_idx}.csv.gz"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let headers = render_headers(&src_clone.headers, &e);
                        let bytes = match fetch_raw_bytes_headers(&url, &headers) {
                            Some(b) => b,
                            None => {
                                eprintln!("csv_gz {}: fetch void — retry in ttl/PHI·2ⁿ", src_idx);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("csv_gz {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("csv_gz {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "sky1" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_sky1_{src_idx}.sky1"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!("sky1 {}: fetch void — retry in ttl/PHI·2ⁿ", src_idx);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("sky1 {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("sky1 {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "coverage_manifest"
                || archive.sources[i].format == "usgs_lidar_coverage"
            {
                let url = archive.sources[i].url.clone();
                let src = archive.sources[i].clone();
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_idx = i;
                let src_ttl = src.ttl;
                let epoch = now;
                let receiver_aperture = archive.receiver_aperture.clone();
                let body_radius = archive
                    .body_ephemerides
                    .get(frame_body_name(&src.frame()).as_str())
                    .and_then(|e| e.props.as_ref())
                    .map(|p| p.radius_m);
                let presences: Vec<PresenceSample> = archive.presence.values().cloned().collect();
                let eph_arc = archive.body_ephemerides.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let name = url.rsplit('/').next().unwrap_or("coverage").to_string();
                    let tmp_path = content_cache(&format!("omegaflow_coverage_{name}"));
                    if !cache_fresh(&tmp_path, src_ttl) {
                        let bytes = match fetch_raw_bytes(&url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "coverage {}: manifest fetch void — retry in ttl/PHI·2ⁿ",
                                    url
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("coverage {}: manifest write void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    let text = match std::fs::read_to_string(&tmp_path) {
                        Ok(t) => t,
                        Err(_) => {
                            eprintln!("coverage {}: manifest read void — retry in ttl/PHI", url);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let shards =
                        omegaflow::archivar::coverage_manifest::parse_coverage_manifest(&text);
                    let fields: Vec<FieldConfig> = src
                        .extracts
                        .iter()
                        .filter_map(|e| match e {
                            Extract::Field(fc) => Some(fc.clone()),
                            _ => None,
                        })
                        .collect();
                    let Some(fc) = fields.first() else {
                        eprintln!(
                            "coverage {}: field undeclared — the block carries no field line",
                            url
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    };
                    let body_name = frame_body_name(&src.frame());
                    let body_medium = eph_arc
                        .get(body_name.as_str())
                        .and_then(|e| e.medium.as_ref());
                    let field = EnclosureField {
                        config: fc,
                        medium: body_medium,
                        body_radius,
                        receiver_aperture: receiver_aperture
                            .for_channel(field_physics(&fc.key).1, fc.aperture),
                        channel_ref: field_physics(&fc.key).1,
                        advection: src.advection(),
                    };
                    let env = AnchorEnvelope {
                        vmax: 0.0,
                        amax: 0.0,
                        pad: 0.0,
                        ttl: src_ttl as f64,
                    };
                    let mut selected = 0usize;
                    for shard in &shards {
                        let resolved = omegaflow::archivar::coverage_manifest::resolve_placement(
                            &shard.placement,
                            shard.crs,
                            shard.epoch,
                            &body_name,
                            epoch,
                            &eph_arc,
                        );
                        if !omegaflow::archivar::coverage_manifest::shard_intersects_hull(
                            &resolved, &presences, &field, &env,
                        ) {
                            continue;
                        }
                        selected += 1;
                        let shard_path = {
                            use std::hash::{Hash, Hasher};
                            let mut h = std::collections::hash_map::DefaultHasher::new();
                            shard.url.hash(&mut h);
                            content_cache(&format!(
                                "omegaflow_coverage_shard_{}_{:016x}",
                                src_idx,
                                h.finish()
                            ))
                        };
                        if cache_fresh(&shard_path, src_ttl) {
                            continue;
                        }
                        if let Some(bytes) = fetch_raw_bytes(&shard.url) {
                            let _ = std::fs::write(&shard_path, &bytes);
                        }
                    }
                    eprintln!(
                        "\r\x1b[Kcoverage {}: {} of {} shards intersect the hull",
                        source_name(&url),
                        selected,
                        shards.len()
                    );
                    let _ = ftx.send(empty(true));
                });
                continue;
            }
            if archive.sources[i].format == "decaps_dr2_stars" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_decaps_dr2_{src_idx}.tsv"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "decaps_dr2 {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_idx
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("decaps_dr2 {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("decaps_dr2 {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "catalog_allwise_psd" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_allwise_psd_{src_idx}.vot"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "catalog_allwise_psd {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_idx
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!(
                                "catalog_allwise_psd {}: write void — retry in ttl/PHI",
                                src_idx
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!(
                            "catalog_allwise_psd {}: extract void — retry in ttl/PHI",
                            src_idx
                        );
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "twomass_psc" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_twomass_psc_{src_idx}.tsv"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "twomass_psc {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_idx
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("twomass_psc {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("twomass_psc {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "swarm_tec" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_swarm_tec_{src_idx}.json"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "swarm_tec {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_idx
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("swarm_tec {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("swarm_tec {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "wallaby_pdr2" | "hips3d"
            ) {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                let fmt = archive.sources[i].format.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_{fmt}_{src_idx}.dat"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!("{fmt} {}: fetch void — retry in ttl/PHI·2ⁿ", src_idx);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("{fmt} {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("{fmt} {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "catalog_charm2" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_charm2_{src_idx}.tsv"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "catalog_charm2 {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_idx
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("catalog_charm2 {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!(
                            "catalog_charm2 {}: extract void — retry in ttl/PHI",
                            src_idx
                        );
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "ndk" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path = content_cache(&format!("omegaflow_ndk_{src_idx}.ndk"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!("ndk {}: fetch void — retry in ttl/PHI·2ⁿ", src_idx);
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("ndk {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("ndk {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            if archive.sources[i].format == "fits" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let eph_arc = archive.body_ephemerides.clone();
                let e = env.clone();
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let url = match render_source_url(
                        &src_clone,
                        RenderCtx {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            tdb: now,
                            r: 0.0,
                            eph: &eph_arc,
                            lsk: &lsk_c,
                        },
                        &e,
                    ) {
                        Some(u) => u,
                        None => {
                            eprintln!("fits {}: url render void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    let tmp_path = content_cache(&format!("omegaflow_fits_{src_idx}.fits"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let headers = render_headers(&src_clone.headers, &e);
                        let bytes = match fetch_raw_bytes_headers(&url, &headers) {
                            Some(b) => b,
                            None => {
                                eprintln!("fits {}: fetch void — retry in ttl/PHI·2ⁿ", src_idx);
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: None,
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: true,
                                    sample_ttl_override: None,
                                });
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("fits {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("fits {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    }
                });
                continue;
            }
            if archive.sources[i].format == "tar_gz_yaml" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let eph_arc = archive.body_ephemerides.clone();
                let e = env.clone();
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let url = match render_source_url(
                        &src_clone,
                        RenderCtx {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            tdb: now,
                            r: 0.0,
                            eph: &eph_arc,
                            lsk: &lsk_c,
                        },
                        &e,
                    ) {
                        Some(u) => u,
                        None => {
                            eprintln!(
                                "tar_gz_yaml {}: url render void — retry in ttl/PHI",
                                src_idx
                            );
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    };
                    let tmp_path = content_cache(&format!("omegaflow_tar_gz_{src_idx}.tgz"));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let headers = render_headers(&src_clone.headers, &e);
                        let bytes = match fetch_raw_bytes_headers(&url, &headers) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "tar_gz_yaml {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_idx
                                );
                                let _ = ftx.send(FetchResult {
                                    source_idx: src_idx,
                                    channels: Vec::new(),
                                    eph_update: None,
                                    asteroid_samples: Vec::new(),
                                    star_samples: Vec::new(),
                                    curves: None,
                                    spectral: None,
                                    fetch_ok: true,
                                    sample_ttl_override: None,
                                });
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!("tar_gz_yaml {}: write void — retry in ttl/PHI", src_idx);
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: None,
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("tar_gz_yaml {}: extract void — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    }
                });
                continue;
            }
            if archive.sources[i].format == "eea_aq_parquet" {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let eph_arc = archive.body_ephemerides.clone();
                let e = env.clone();
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let url = match render_source_url(
                        &src_clone,
                        RenderCtx {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            tdb: now,
                            r: 0.0,
                            eph: &eph_arc,
                            lsk: &lsk_c,
                        },
                        &e,
                    ) {
                        Some(u) => u,
                        None => {
                            eprintln!(
                                "eea_aq_parquet {}: url render void — retry in ttl/PHI",
                                src_idx
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    };
                    let body = render_source_body(
                        &src_clone,
                        RenderCtx {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            tdb: now,
                            r: 0.0,
                            eph: &eph_arc,
                            lsk: &lsk_c,
                        },
                    );
                    let Some(body) = body else {
                        eprintln!(
                            "eea_aq_parquet {}: post_body absent — refused, retry in ttl/PHI",
                            src_idx
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    };
                    let mut headers = render_headers(&src_clone.headers, &e);
                    if !headers
                        .iter()
                        .any(|(k, _)| k.eq_ignore_ascii_case("Content-Type"))
                    {
                        headers.push((
                            "Content-Type".to_string(),
                            omegaflow::archivar::eea::EEA_AQ_CONTENT_TYPE.to_string(),
                        ));
                    }
                    let files =
                        match omegaflow::archivar::eea::fetch_eea_aq(&url, body.as_str(), &headers)
                        {
                            Some(f) => f,
                            None => {
                                eprintln!(
                                    "eea_aq_parquet {}: two-stage fetch void — retry in ttl/PHI·2ⁿ",
                                    src_idx
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                    let value_fields: Vec<FieldConfig> = src_clone
                        .extracts
                        .iter()
                        .filter_map(|ext| match ext {
                            Extract::Field(fc) => Some(fc.clone()),
                            _ => None,
                        })
                        .collect();
                    if value_fields.is_empty() {
                        eprintln!(
                            "eea_aq_parquet {}: field undeclared — the block carries no field line",
                            src_idx
                        );
                        let _ = ftx.send(empty(true));
                        return;
                    }
                    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
                    for (file_url, file_bytes) in files {
                        let Some(cols) = omegaflow::archivar::parquet::parse_parquet(&file_bytes)
                        else {
                            eprintln!(
                                "eea_aq_parquet {}: {} B carry no parquet contract",
                                file_url,
                                file_bytes.len()
                            );
                            continue;
                        };
                        let Some(m) = omegaflow::archivar::eea::latest_measurement(&cols) else {
                            eprintln!(
                                "eea_aq_parquet {}: no measured value row — nothing manifests",
                                file_url
                            );
                            continue;
                        };
                        let Some(epoch) = lsk_c.unix_to_tdb(m.epoch_unix) else {
                            continue;
                        };
                        for fc in &value_fields {
                            if !fc.key.eq_ignore_ascii_case("Value") {
                                continue;
                            }
                            channels.push((
                                Channel {
                                    z: 0.0,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch,
                                    station_code: None,
                                    position: Position::Source,
                                    name: fc.name.clone(),
                                    value: m.value,
                                },
                                fc.clone(),
                            ));
                        }
                    }
                    let _ = ftx.send(FetchResult {
                        source_idx: src_idx,
                        channels,
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok: true,
                        sample_ttl_override: None,
                    });
                });
                continue;
            }
            if matches!(
                archive.sources[i].format.as_str(),
                "alerce_ztf"
                    | "lamost_dr10"
                    | "osc_transients"
                    | "heasarc_w3browse"
                    | "blinkverse"
                    | "blinkverse_frb"
                    | "exofop_toi"
            ) {
                begin_fetch(&mut archive.origins, i as u32, now);
                let ftx = fetch_tx.clone();
                let src_clone = archive.sources[i].clone();
                let src_idx = i;
                let lsk_c = lsk.clone();
                thread::spawn(move || {
                    let empty = |fetch_ok: bool| FetchResult {
                        source_idx: src_idx,
                        channels: Vec::new(),
                        eph_update: None,
                        asteroid_samples: Vec::new(),
                        star_samples: Vec::new(),
                        curves: None,
                        spectral: None,
                        fetch_ok,
                        sample_ttl_override: None,
                    };
                    let tmp_path =
                        content_cache(&format!("omegaflow_{}_{src_idx}.csv", src_clone.format));
                    if !cache_fresh(&tmp_path, src_clone.ttl) {
                        let bytes = match fetch_raw_bytes(&src_clone.url) {
                            Some(b) => b,
                            None => {
                                eprintln!(
                                    "{} {}: fetch void — retry in ttl/PHI·2ⁿ",
                                    src_clone.format, src_idx
                                );
                                let _ = ftx.send(empty(false));
                                return;
                            }
                        };
                        if std::fs::write(&tmp_path, &bytes).is_err() {
                            eprintln!(
                                "{} {}: write void — retry in ttl/PHI",
                                src_clone.format, src_idx
                            );
                            let _ = ftx.send(empty(true));
                            return;
                        }
                    }
                    if let ExtractResult::Measurements(channels) =
                        extract(&src_clone, &tmp_path, now, &lsk_c)
                    {
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!(
                            "{} {}: extract void — retry in ttl/PHI",
                            src_clone.format, src_idx
                        );
                        let _ = ftx.send(empty(true));
                    }
                });
                continue;
            }
            let mut fields: Vec<FieldConfig> = Vec::new();
            for ext in &archive.sources[i].extracts {
                fields.extend(extract_fields(ext));
            }
            let Some(r) = dispatch_reach(
                &fields,
                archive.sources[i].ttl as f64,
                archive.sources[i].advection(),
            ) else {
                if fields.is_empty() {
                    eprintln!(
                        "source {} [{}]: carries no field lines — refused, retry in ttl/PHI",
                        i, archive.sources[i].format
                    );
                    if let Ok(mut ledger) = refusal_ledger.lock() {
                        ledger.register(&archive.sources[i].url, "gate-no-field-lines");
                    }
                } else {
                    eprintln!(
                        "source {} [{}]: no field carries a propagation law — refused, retry in ttl/PHI",
                        i, archive.sources[i].format
                    );
                    if let Ok(mut ledger) = refusal_ledger.lock() {
                        ledger.register(&archive.sources[i].url, "gate-no-propagation");
                    }
                }
                continue;
            };
            let pos = match &archive.sources[i].frame() {
                Frame::Surface {
                    lat,
                    lon,
                    alt,
                    body_name,
                } => {
                    let Some(alt) = *alt else {
                        continue;
                    };
                    if let Some(p) = body_fixed_to_icrs(
                        body_name,
                        *lat,
                        *lon,
                        alt,
                        now,
                        &archive.body_ephemerides,
                    ) {
                        (p[0], p[1], p[2])
                    } else {
                        continue;
                    }
                }
                Frame::Barycenter { body_name, scale } => {
                    if let Some(bp) =
                        body_barycenter_position(body_name, now, &archive.body_ephemerides)
                    {
                        (bp[0] * scale, bp[1] * scale, bp[2] * scale)
                    } else {
                        continue;
                    }
                }
                Frame::Manifest => continue,
            };
            let presences: Vec<PresenceSample> = archive.presence.values().cloned().collect();
            let anchor_body = frame_body_name(&archive.sources[i].frame());
            let body_props = archive
                .body_ephemerides
                .get(anchor_body.as_str())
                .and_then(|e| e.props.as_ref());
            let body_radius = match body_props {
                Some(p) => p.radius_m,
                None => f64::NAN,
            };
            let v_anchor =
                anchor_velocity(&archive.sources[i].frame(), now, &archive.body_ephemerides);
            if !presence_gate(&presences, pos, r, body_radius, v_anchor, median_fetch) {
                continue;
            }
            begin_fetch(&mut archive.origins, i as u32, now);
            let ftx = fetch_tx.clone();
            let src_clone = archive.sources[i].clone();
            let eph_arc = archive.body_ephemerides.clone();
            let e = env.clone();
            let src_idx = i;
            let lsk_c = lsk.clone();
            let rl = refusal_ledger.clone();
            let presence_center = presences.first().map(|p| (p.2, p.3, p.4));
            thread::spawn(move || {
                if src_clone.fanout_cap > 0 {
                    if let Some(ref su) = src_clone.stations_url {
                        let channels = fanout_fetch(
                            &src_clone,
                            su,
                            FanoutCtx {
                                x: pos.0,
                                y: pos.1,
                                z: pos.2,
                                presence: presence_center,
                                now,
                                r,
                                eph: &eph_arc,
                                env: &e,
                                lsk: &lsk_c,
                                refusal_ledger: rl.as_ref(),
                            },
                        );
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels,
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    } else {
                        eprintln!("fanout {}: stations_url absent — retry in ttl/PHI", src_idx);
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                    }
                    return;
                }
                let url = match render_source_url(
                    &src_clone,
                    RenderCtx {
                        x: pos.0,
                        y: pos.1,
                        z: pos.2,
                        tdb: now,
                        r,
                        eph: &eph_arc,
                        lsk: &lsk_c,
                    },
                    &e,
                ) {
                    Some(u) => u,
                    None => {
                        eprintln!("source {}: url render void — retry in ttl/PHI", src_idx);
                        if let Ok(mut ledger) = rl.lock() {
                            ledger.register(&src_clone.url, "url-render-void");
                        }
                        let _ = ftx.send(FetchResult {
                            source_idx: src_idx,
                            channels: Vec::new(),
                            eph_update: None,
                            asteroid_samples: Vec::new(),
                            star_samples: Vec::new(),
                            curves: None,
                            spectral: None,
                            fetch_ok: true,
                            sample_ttl_override: None,
                        });
                        return;
                    }
                };
                let body = render_source_body(
                    &src_clone,
                    RenderCtx {
                        x: pos.0,
                        y: pos.1,
                        z: pos.2,
                        tdb: now,
                        r,
                        eph: &eph_arc,
                        lsk: &lsk_c,
                    },
                );
                let headers = render_headers(&src_clone.headers, &e);
                let raw = match fetch_one_with_age(
                    &url,
                    body.as_deref(),
                    &headers,
                    src_clone.ttl,
                    Some(now),
                ) {
                    Some((b, _)) => Some(b),
                    None => None,
                };
                let fetch_ok = raw.is_some();
                let sample_ttl_override = None;
                let channels = match raw {
                    Some(ref r) => match extract(&src_clone, r, now, &lsk_c) {
                        ExtractResult::Measurements(v) => {
                            if v.is_empty() {
                                eprintln!("source {}: extract returned no measurements", src_idx);
                                if let Ok(mut ledger) = rl.lock() {
                                    ledger.register(&src_clone.url, "extract-void");
                                }
                            }
                            v
                        }
                        ExtractResult::WithEphemeris(v, eph) => {
                            let _ = ftx.send(FetchResult {
                                source_idx: src_idx,
                                channels: Vec::new(),
                                eph_update: src_clone.body.clone().map(|b| (b, *eph)),
                                asteroid_samples: Vec::new(),
                                star_samples: Vec::new(),
                                curves: None,
                                spectral: None,
                                fetch_ok: true,
                                sample_ttl_override: None,
                            });
                            v
                        }
                    },
                    None => {
                        eprintln!("source {}: fetch void — retry in ttl/PHI·2ⁿ", src_idx);
                        if let Ok(mut ledger) = rl.lock() {
                            ledger.register(&src_clone.url, "fetch-void");
                        }
                        Vec::new()
                    }
                };
                let _ = ftx.send(FetchResult {
                    source_idx: src_idx,
                    channels,
                    eph_update: None,
                    asteroid_samples: Vec::new(),
                    star_samples: Vec::new(),

                    curves: None,
                    spectral: None,
                    fetch_ok,
                    sample_ttl_override,
                });
            });
        }
        {
            let old = archive.field.clone();
            let retained_estimate: usize = old.cache.cells.values().map(|v| v.len()).sum::<usize>()
                + old
                    .cache
                    .star_cells
                    .values()
                    .map(|v| v.len())
                    .sum::<usize>();
            let mut all: Vec<Arc<Sample>> = Vec::with_capacity(
                fetched_samples.len()
                    + retained_estimate
                    + archive.body_ephemerides.len() * 2
                    + archive.asteroid_samples.len(),
            );
            all.extend(fetched_samples.drain(..).map(Arc::new));
            for v in old
                .cache
                .cells
                .values()
                .chain(old.cache.star_cells.values())
            {
                for s in v {
                    if matches!(s.source, SampleSource::Ephemeris) {
                        continue;
                    }
                    if (now - s.epoch).abs() <= s.ttl * 64.0 {
                        all.push(Arc::clone(s));
                    }
                }
            }
            for (name, eph) in archive.body_ephemerides.iter() {
                if let Some(props) = &eph.props
                    && props.radius_m > 0.0
                {
                    let Some(body_src) = archive
                        .sources
                        .iter()
                        .find(|s| s.body.as_deref() == Some(name.as_str()))
                    else {
                        continue;
                    };
                    let body_ttl = body_src.ttl as f64;
                    let frame = Frame::Barycenter {
                        body_name: name.clone(),
                        scale: 1.0,
                    };
                    for (channel, sensor) in body_channels(name, props, now) {
                        if let Some(mut sample) = anchor(
                            &channel,
                            &sensor,
                            body_ttl,
                            sensor.model_binding().0,
                            sensor.model_binding().1,
                            omegaflow::archivar::SLOT_ABSENT,
                            Some(archive.sources.len() as u32),
                            Some(&frame),
                            None,
                            &archive.body_ephemerides,
                        ) {
                            sample.source = SampleSource::Ephemeris;
                            all.push(Arc::new(sample));
                        }
                    }
                }
            }
            all.extend(archive.asteroid_samples.iter().cloned());
            all.extend(archive.star_samples.iter().cloned());
            let (static_catalog, mut temporal): (Vec<Arc<Sample>>, Vec<Arc<Sample>>) =
                all.into_iter().partition(|s| is_static(s));
            if static_catalog.len() > MAX_SAMPLES {
                eprintln!(
                    "static field in {} exceeds the wire budget (cap {}) — the static admission gate is a register duty, the sky is never silently trimmed",
                    static_catalog.len(),
                    MAX_SAMPLES
                );
            }
            let temporal_cap = MAX_SAMPLES.saturating_sub(static_catalog.len());
            let ring = temporal_ring_shared(&static_catalog, &mut temporal, temporal_cap);
            if ring.temporal_dropped > 0 {
                eprintln!(
                    "temporal ring: static in {}, temporal in {}, kept {}, dropped {} (cap {})",
                    ring.static_in,
                    ring.temporal_in,
                    ring.temporal_kept,
                    ring.temporal_dropped,
                    temporal_cap
                );
            }
            let mut field_samples = static_catalog;
            field_samples.append(&mut temporal);
            let volumes = match archive.volumes.lock() {
                Ok(v) => v.iter().map(|(_, vol)| vol.clone()).collect(),
                Err(poisoned) => poisoned
                    .into_inner()
                    .iter()
                    .map(|(_, vol)| vol.clone())
                    .collect(),
            };
            let bayestar = match archive.bayestar.lock() {
                Ok(s) => s.clone(),
                Err(poisoned) => poisoned.into_inner().clone(),
            };
            archive.field = Arc::new(build_buffer(
                field_samples,
                cadence,
                archive.body_ephemerides.clone(),
                archive.curves.clone(),
                archive.spectral.clone(),
                volumes,
                bayestar,
            ));
        }
        let f = archive.field.clone();
        for r in &mut radiators {
            r.accept(f.clone());
        }
        let elapsed = match lsk.system_now_tdb() {
            Some(t) => t - wall_entered,
            None => cadence,
        };
        if elapsed < cadence {
            thread::sleep(std::time::Duration::from_secs_f64(cadence - elapsed));
        }
    }
}

#[cfg(test)]
mod series_field_name_tests {
    use super::{ambiguous_field_names, series_channel_name, series_field_name};

    #[test]
    fn joins_static_table_or_data_driven_names() {
        let names = vec!["TIME_OFFSET".to_string(), "RADIOMETER1".to_string()];
        assert_eq!(
            series_field_name("pds3_fixed_width", 1, &names),
            Some("RADIOMETER1")
        );
        assert_eq!(series_field_name("pds3_fixed_width", 5, &names), None);
        assert_eq!(
            series_field_name("rpw_efield", omegaflow::rpw::COMP_EY, &[]),
            Some("rpw_e_y")
        );
        assert_eq!(series_field_name("rpw_efield", 99, &[]), None);
    }

    #[test]
    fn qualifies_the_channel_identity_with_the_station() {
        assert_eq!(
            series_channel_name("intermagnet_dbdt", "intermagnet_dbdt", Some("ABK"), false),
            "intermagnet_dbdt_abk"
        );
        assert_eq!(
            series_channel_name("intermagnet_dbdt", "intermagnet_dbdt", Some("SOD"), false),
            "intermagnet_dbdt_sod"
        );
        assert_eq!(
            series_channel_name("intermagnet_dbdt", "intermagnet_dbdt", None, false),
            "intermagnet_dbdt"
        );
    }

    #[test]
    fn carries_the_key_when_one_name_holds_two_resolutions() {
        assert_eq!(
            series_channel_name("intermagnet_dbdt", "abk_dbdt_pt1h", Some("ABK"), true),
            "abk_dbdt_pt1h_abk"
        );
        assert_eq!(
            series_channel_name("intermagnet_dbdt", "abk_dbdt_pt1m", Some("ABK"), true),
            "abk_dbdt_pt1m_abk"
        );
        assert_ne!(
            series_channel_name("intermagnet_dbdt", "abk_dbdt_pt1h", Some("ABK"), true),
            series_channel_name("intermagnet_dbdt", "abk_dbdt_pt1m", Some("ABK"), true),
            "the two resolutions must not share one channel identity"
        );
    }

    #[test]
    fn one_name_per_station_stays_key_free() {
        let sources = omegaflow::archivar::parse_sources(
            "url https://example.com/abk1h\nttl 3600\nstation ABK\nfield abk_dbdt_pt1h intermagnet_dbdt inverse-square em nT 3600 0.0 0.0\n\
             url https://example.com/sod1h\nttl 3600\nstation SOD\nfield sod_dbdt_pt1h intermagnet_dbdt inverse-square em nT 3600 0.0 0.0\n",
        );
        let ambiguous = ambiguous_field_names(&sources);
        assert!(
            ambiguous.is_empty(),
            "no station holds two keys for one name"
        );
    }

    #[test]
    fn two_resolutions_of_one_name_are_ambiguous_per_station() {
        let sources = omegaflow::archivar::parse_sources(
            "url https://example.com/abk1h\nttl 3600\nstation ABK\nfield abk_dbdt_pt1h intermagnet_dbdt inverse-square em nT 3600 0.0 0.0\n\
             url https://example.com/abk1m\nttl 3600\nstation ABK\nfield abk_dbdt_pt1m intermagnet_dbdt inverse-square em nT 60 0.0 0.0\n",
        );
        let ambiguous = ambiguous_field_names(&sources);
        assert_eq!(ambiguous.len(), 1);
        assert!(ambiguous.contains(&("intermagnet_dbdt".to_string(), Some("ABK".to_string()))));
    }
}

#[cfg(test)]
mod acoustic_sink_tests {
    use super::parse_sink_names;

    #[test]
    fn parse_sink_names_reads_the_live_sink_list() {
        let text = "51\talsa_output.example.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tSUSPENDED\n662\tbluez_output.example_sink.1\tPipeWire\ts16le 2ch 48000Hz\tRUNNING\n";
        assert_eq!(
            parse_sink_names(text),
            vec![
                "alsa_output.example.analog-stereo".to_string(),
                "bluez_output.example_sink.1".to_string()
            ]
        );
    }

    #[test]
    fn parse_sink_names_refuses_a_fieldless_line() {
        assert!(parse_sink_names("").is_empty());
        assert!(parse_sink_names("only-one-field\n").is_empty());
    }
}

fn acoustic_sink() -> Option<Box<dyn std::io::Write + Send>> {
    let value = match std::env::var("OMEGAFLOW_ACOUSTIC") {
        Ok(v) => v,
        Err(_) => return None,
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "-" || trimmed == "stdout" {
        return Some(Box::new(std::io::stdout()));
    }
    if trimmed == "auto" {
        let mut sinks = Vec::new();
        for name in live_acoustic_sinks() {
            let args = vec![
                "--rate=48000".to_string(),
                "--channels=2".to_string(),
                "--format=s16le".to_string(),
                format!("--device={name}"),
            ];
            if let Some(stdin) = spawn_acoustic_player("pacat", &args) {
                sinks.push(stdin);
            }
        }
        if sinks.is_empty() {
            return None;
        }
        return Some(Box::new(AcousticFanout(sinks)));
    }
    let mut parts = trimmed.split_whitespace();
    let program = parts.next()?;
    let args: Vec<String> = parts.map(str::to_string).collect();
    spawn_acoustic_player(program, &args)
        .map(|stdin| Box::new(stdin) as Box<dyn std::io::Write + Send>)
}

fn feed_beat_to_hrv(
    name: &str,
    value: f64,
    nn_buf: &mut Vec<f64>,
    vagus: &mut omegaflow::archivar::hrv::VagusTone,
    tone_code: &std::sync::atomic::AtomicU8,
) {
    if !matches!(name, "nn" | "rr" | "ibi") || !value.is_finite() {
        return;
    }
    nn_buf.push(value);
    if nn_buf.len() > omegaflow::archivar::hrv::NN_WINDOW {
        nn_buf.remove(0);
    }
    if nn_buf.len() >= 3
        && let Some(r) = omegaflow::archivar::hrv::rmssd(nn_buf.as_slice())
        && let Some(tone) = vagus.feed(r)
    {
        tone_code.store(
            omegaflow::archivar::hrv::tone_code(Some(tone)),
            std::sync::atomic::Ordering::SeqCst,
        );
    }
}

fn spawn_acoustic_player(program: &str, args: &[String]) -> Option<std::process::ChildStdin> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let stdin = child.stdin.take()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Some(stdin)
}

fn live_acoustic_sinks() -> Vec<String> {
    let output = match std::process::Command::new("pactl")
        .args(["list", "short", "sinks"])
        .output()
    {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    match String::from_utf8(output.stdout) {
        Ok(text) => parse_sink_names(&text),
        Err(_) => Vec::new(),
    }
}

struct AcousticFanout(Vec<std::process::ChildStdin>);

impl std::io::Write for AcousticFanout {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut accepted = 0usize;
        for sink in &mut self.0 {
            if std::io::Write::write_all(sink, buf).is_ok() {
                accepted += 1;
            }
        }
        if accepted == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "no acoustic sink accepted the frame",
            ));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        for sink in &mut self.0 {
            let _ = std::io::Write::flush(sink);
        }
        Ok(())
    }
}

pub struct StderrRadiator {
    pub last_line: String,
    pub interactive: bool,
}

impl Radiator for StderrRadiator {
    fn accept(&mut self, field: Arc<Buffer>) {
        let mut body_samples = 0usize;
        let mut api_samples = 0usize;
        let mut sensor_samples = 0usize;
        let mut body_src: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut api_src: std::collections::HashSet<u32> = std::collections::HashSet::new();
        for cell in field
            .cache
            .cells
            .values()
            .chain(field.cache.star_cells.values())
        {
            for sample in cell {
                match sample.source {
                    SampleSource::Sensor => sensor_samples += 1,
                    SampleSource::Source(idx) => {
                        api_samples += 1;
                        api_src.insert(idx);
                    }
                    SampleSource::Ephemeris => {
                        body_samples += 1;
                        body_src.insert(sample.name.split('.').next().unwrap_or("").to_string());
                    }
                }
            }
        }
        let line = format!(
            "omegaflow v{} | φ v8 | body: {} sources, {} samples | api: {} sources, {} samples | sensor: {} samples",
            env!("CARGO_PKG_VERSION"),
            body_src.len(),
            body_samples,
            api_src.len(),
            api_samples,
            sensor_samples,
        );
        let prev_len = self.last_line.chars().count();
        if self.interactive {
            let pad = " ".repeat(prev_len.saturating_sub(line.chars().count()));
            eprint!("\r{}{}", line, pad);
        } else if line != self.last_line {
            eprintln!("{}", line);
        }
        self.last_line = line;
    }
}
