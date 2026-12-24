use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use omegaflow::archivar::ephemeris::{body_of_ephemeris_asset, body_table};
use omegaflow::archivar::geoid::{WGS84_A_M, WGS84_F};
use omegaflow::archivar::motion::{
    BodyProperties, CHEBYSHEV_N, ChebyshevGranule, body_fixed_direction_to_icrs,
};
use omegaflow::archivar::{
    BodyEphemeris, LeapSeconds, aem, aux, body_barycenter_position, body_barycenter_velocity,
    body_fixed_vector_to_icrs, csp, embedded_lsk, gfc, icrs_to_body_fixed, oem,
    parse_ephemeris_binary, parse_iso_tdb, tdm,
};
use omegaflow::odp;

struct Station {
    body: String,
    x_m: f64,
    y_m: f64,
    z_m: f64,
    vx_m_per_year: f64,
    vy_m_per_year: f64,
    vz_m_per_year: f64,
    epoch_year: f64,
    dry_offset_m: Option<f64>,
}

fn load_stations(path: &Path) -> Option<HashMap<String, Station>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let Some(name) = parts.next() else {
            continue;
        };
        let Some(body) = parts.next() else {
            continue;
        };
        let numbers: Vec<f64> = (0..7)
            .map(|_| parts.next().and_then(|p| p.trim().parse::<f64>().ok()))
            .collect::<Option<Vec<f64>>>()?;
        let dry_offset_m = match parts.next() {
            Some(part) => {
                let value = part.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.parse::<f64>().ok()?)
                }
            }
            None => None,
        };
        out.insert(
            name.to_string(),
            Station {
                body: body.to_string(),
                x_m: numbers[0],
                y_m: numbers[1],
                z_m: numbers[2],
                vx_m_per_year: numbers[3],
                vy_m_per_year: numbers[4],
                vz_m_per_year: numbers[5],
                epoch_year: numbers[6],
                dry_offset_m,
            },
        );
    }
    (!out.is_empty()).then_some(out)
}

fn load_ephemeris(path: &Path) -> Option<HashMap<String, BodyEphemeris>> {
    let bytes = std::fs::read(path).ok()?;
    let ephemeris = parse_ephemeris_binary(&bytes)?;
    let name = body_of_ephemeris_asset(path.to_str()?)?;
    let mut map = HashMap::new();
    map.insert(name, ephemeris);
    Some(map)
}

fn station_position(
    station: &Station,
    tdb: f64,
    ephemerides: &HashMap<String, BodyEphemeris>,
) -> Option<[f64; 3]> {
    let years = tdb / 86400.0 / 365.25 + 2000.0;
    let dt = years - station.epoch_year;
    let itrf_m = [
        station.x_m + station.vx_m_per_year * dt,
        station.y_m + station.vy_m_per_year * dt,
        station.z_m + station.vz_m_per_year * dt,
    ];
    body_fixed_vector_to_icrs(&station.body, itrf_m, tdb, ephemerides)
}

fn target_state(
    points: &[oem::OemPoint],
    t: f64,
    body: &str,
    ephemerides: Option<&HashMap<String, BodyEphemeris>>,
    barycentric: bool,
) -> Option<([f64; 3], [f64; 3])> {
    let position_km = oem::position_at(points, t)?;
    let step = 1.0;
    let before = oem::position_at(points, t - step).unwrap_or(position_km);
    let after = oem::position_at(points, t + step).unwrap_or(position_km);
    let velocity_km_s = [
        (after[0] - before[0]) / (2.0 * step),
        (after[1] - before[1]) / (2.0 * step),
        (after[2] - before[2]) / (2.0 * step),
    ];
    if barycentric {
        return Some((position_km, velocity_km_s));
    }
    let map = ephemerides?;
    let offset_m = body_barycenter_position(body, t, map)?;
    let offset_km = [
        offset_m[0] / 1000.0,
        offset_m[1] / 1000.0,
        offset_m[2] / 1000.0,
    ];
    Some((
        [
            position_km[0] + offset_km[0],
            position_km[1] + offset_km[1],
            position_km[2] + offset_km[2],
        ],
        velocity_km_s,
    ))
}

fn tdm_files(package: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for directory in ["DSN_data", "ESTRACK_data"] {
        let Ok(entries) = std::fs::read_dir(package.join(directory)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.contains("METEO") {
                continue;
            }
            if name.ends_with(".tdm") || name.ends_with(".tdm.txt") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn station_complex(name: &str) -> Option<&'static str> {
    match name {
        "DSS-15" | "DSS-24" | "DSS-25" => Some("C10"),
        "DSS-54" | "DSS-55" => Some("C60"),
        "NN11" => Some("74"),
        _ => None,
    }
}

fn load_tropo(package: &Path) -> Option<tdm::TropoSeries> {
    let entries = std::fs::read_dir(package.join("ESTRACK_data")).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.contains("METEO") || !name.ends_with(".tdm") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(parsed) = tdm::parse_tdm(&text)
            && let Some(series) = tdm::TropoSeries::from_tdm(&parsed)
        {
            return Some(series);
        }
    }
    None
}

fn load_ionosphere(package: &Path) -> Vec<csp::CspAdjust> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(package.join("DSN_data")) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|ext| ext == "csp") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(mut parsed) = csp::parse_csp(&text) {
            out.append(&mut parsed);
        }
    }
    out
}

fn iono_at(adjustments: &[csp::CspAdjust], complex: &str, unix: f64) -> Option<f64> {
    adjustments
        .iter()
        .filter(|adjustment| {
            adjustment.part.contains("CHPART") && adjustment.complex.trim() == complex
        })
        .find_map(|adjustment| adjustment.at(unix))
}

fn check_range(
    package: &Path,
    earth_path: Option<&Path>,
    stations_path: Option<&Path>,
    transponder_override: Option<f64>,
) -> Option<()> {
    let earth_path = earth_path?;
    let stations_path = stations_path?;
    let stations = load_stations(stations_path)?;
    let ephemerides = load_ephemeris(earth_path)?;
    let text = std::fs::read_to_string(package.join("ros.oem")).ok()?;
    let segments = oem::parse_oem(&text)?;
    let center = segments
        .first()
        .map(|segment| segment.center_name.clone())?;
    let barycentric = center.to_ascii_uppercase().contains("BARYCENTER");
    let center_body = center.to_ascii_lowercase();
    let points = oem::positions_in_center(&segments, &center);
    if points.is_empty() {
        return None;
    }
    let lsk = embedded_lsk()?;
    let c_km_s = omegaflow::archivar::C_LIGHT / 1000.0;
    let mut total = 0usize;
    let mut absent = 0usize;
    for path in tdm_files(package) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(parsed) = tdm::parse_tdm(&text) else {
            continue;
        };
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("<unnamed>")
            .to_string();
        let mut count = 0usize;
        let mut wraps_low = i64::MAX;
        let mut wraps_high = i64::MIN;
        let mut residual_low = f64::INFINITY;
        let mut residual_high = f64::NEG_INFINITY;
        let carrier_hz = tdm::observations(&parsed)
            .find(|observation| observation.name == "TRANSMIT_FREQ")
            .map(|observation| observation.value);
        for block in &parsed.blocks {
            let Some(unit) = block.meta.range_unit() else {
                continue;
            };
            let unit_seconds = match unit {
                tdm::RangeUnit::Ru => block.meta.transmit_band.as_deref().and_then(|band| {
                    carrier_hz.and_then(|carrier| tdm::range_unit_seconds(band, carrier))
                }),
                tdm::RangeUnit::Seconds => Some(1.0),
            };
            let Some(unit_seconds) = unit_seconds else {
                absent += block
                    .observations
                    .iter()
                    .filter(|observation| observation.name == "RANGE")
                    .count();
                continue;
            };
            let Some(station_name) = block.meta.participant_1.clone() else {
                continue;
            };
            let Some(station) = stations.get(&station_name) else {
                continue;
            };
            let Some(reference) = block.meta.timetag_reference() else {
                continue;
            };
            let transponder = match transponder_override.or(block.meta.transponder_delay_s()) {
                Some(value) => value,
                None => {
                    absent += block
                        .observations
                        .iter()
                        .filter(|observation| observation.name == "RANGE")
                        .count();
                    continue;
                }
            };
            for observation in &block.observations {
                if observation.name != "RANGE" {
                    continue;
                }
                let Some(label) = parse_iso_tdb(&observation.time, &lsk) else {
                    absent += 1;
                    continue;
                };
                let station_at = |t: f64| {
                    station_position(station, t, &ephemerides).map(|position| {
                        [
                            position[0] / 1000.0,
                            position[1] / 1000.0,
                            position[2] / 1000.0,
                        ]
                    })
                };
                let target = |t: f64| {
                    target_state(&points, t, &center_body, Some(&ephemerides), barycentric)
                };
                let Some(solution) =
                    tdm::observation_light_time_station(label, reference, station_at, target)
                else {
                    absent += 1;
                    continue;
                };
                let reference_two_way_s = solution.receive_tdb - solution.transmit_tdb;
                let Some(reading) = tdm::unfold_range(
                    observation.value,
                    block.meta.range_modulus,
                    Some(unit_seconds),
                    reference_two_way_s,
                    transponder,
                ) else {
                    absent += 1;
                    continue;
                };
                let corrected = match block.meta.correction_range {
                    Some(value) => reading.unfolded_seconds + value,
                    None => reading.unfolded_seconds,
                };
                let station_delay = match (block.meta.transmit_delay_s, block.meta.receive_delay_s)
                {
                    (Some(transmit), Some(receive)) => Some(transmit + receive),
                    _ => None,
                };
                let (residual_m, delay_text) = match station_delay {
                    Some(delay) => (
                        (corrected - transponder - delay - reference_two_way_s) * c_km_s * 1000.0
                            / 2.0,
                        format!("{:.0} ns", delay * 1.0e9),
                    ),
                    None => (
                        (corrected - transponder - reference_two_way_s) * c_km_s * 1000.0 / 2.0,
                        "pending".to_string(),
                    ),
                };
                let unit_text = match unit {
                    tdm::RangeUnit::Ru => "RU",
                    tdm::RangeUnit::Seconds => "S",
                };
                let modulus_text = match (block.meta.range_modulus, reading.modulus_seconds) {
                    (Some(value), Some(seconds)) => format!("{value} {unit_text} ({seconds:.9} s)"),
                    _ => "pending".to_string(),
                };
                let transponder_text = format!("{:.0} ns", transponder * 1.0e9);
                let correction_text = match block.meta.correction_range {
                    Some(value) => format!("{value:+.9} s"),
                    None => "pending".to_string(),
                };
                println!(
                    "rosetta_od: range {file} {station_name} label {} — raw {} {unit_text} · modulus {modulus_text} · wraps {} · unfolded {:.9} s · oem {:.3} km · one-way {:.3} km · residual {:+.3} m · transponder {transponder_text} · delay {delay_text} · corr {correction_text}",
                    observation.time,
                    observation.value,
                    reading.wraps,
                    reading.unfolded_seconds,
                    reference_two_way_s * c_km_s / 2.0,
                    reading.one_way_km,
                    residual_m
                );
                count += 1;
                total += 1;
                wraps_low = wraps_low.min(reading.wraps);
                wraps_high = wraps_high.max(reading.wraps);
                residual_low = residual_low.min(residual_m);
                residual_high = residual_high.max(residual_m);
            }
        }
        if count > 0 {
            println!(
                "rosetta_od: range {file} {count} reading(s) — wraps {wraps_low}..{wraps_high} · residual {residual_low:+.3}..{residual_high:+.3} m"
            );
        }
    }
    println!(
        "rosetta_od: range {total} reading(s), {absent} absent; raw and unfolded are named per reading"
    );
    Some(())
}

fn parse_vec3(text: &str) -> Option<[f64; 3]> {
    let values: Vec<f64> = text
        .split(',')
        .map(|part| part.trim().parse::<f64>().ok())
        .collect::<Option<Vec<f64>>>()?;
    if values.len() != 3 || values.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some([values[0], values[1], values[2]])
}

fn check_antenna(
    package: &Path,
    lga_f: Option<[f64; 3]>,
    lga_r: Option<[f64; 3]>,
    hga_phase: Option<[f64; 3]>,
) -> Option<()> {
    let text = std::fs::read_to_string(package.join("ros.oem")).ok()?;
    let segments = oem::parse_oem(&text)?;
    let points = oem::positions_in_center(&segments, "EARTH");
    let (perigee_index, _) = points.iter().enumerate().min_by(|a, b| {
        let ra = norm3(a.1.position_km);
        let rb = norm3(b.1.position_km);
        ra.total_cmp(&rb)
    })?;
    let perigee = &points[perigee_index];
    let seconds = perigee.seconds;
    let mjd2000 = seconds / 86_400.0 + 0.5;
    let radius_km = norm3(perigee.position_km);
    let los_icrs = [
        -perigee.position_km[0] / radius_km,
        -perigee.position_km[1] / radius_km,
        -perigee.position_km[2] / radius_km,
    ];
    let aem_path = package.join("ros.aem");
    let attitude = std::fs::read_to_string(&aem_path)
        .ok()
        .and_then(|aem_text| aem::parse_aem(&aem_text));
    let degree = attitude
        .as_ref()
        .and_then(|segments| segments.iter().find_map(|s| s.interpolation_degree));
    let los_body = match (attitude.as_ref(), degree) {
        (Some(segments), Some(degree)) => {
            let q = aem::quaternion_at(segments, seconds, degree as usize)?;
            Some(aem::to_body_frame(q, los_icrs))
        }
        _ => None,
    };
    let com = std::fs::read_to_string(package.join("AUXILIARY_data/com.ascii"))
        .ok()
        .and_then(|text| aux::parse_aux(&text))
        .and_then(|file| aux::interpolate_at(&file, mjd2000))
        .and_then(|(values, _, _)| {
            (values.len() >= 3).then_some([values[0], values[1], values[2]])
        });
    let hga = std::fs::read_to_string(package.join("AUXILIARY_data/hga.ascii"))
        .ok()
        .and_then(|text| aux::parse_aux(&text))
        .and_then(|file| aux::interpolate_at(&file, mjd2000))
        .and_then(|(values, _, _)| (values.len() >= 2).then_some([values[0], values[1]]));
    println!(
        "rosetta_od: antenna perigee {seconds:.3} s (MJD2000 {mjd2000:.6}) — earth line of sight in body frame {}",
        match los_body {
            Some(v) => format!("[{:+.6}, {:+.6}, {:+.6}]", v[0], v[1], v[2]),
            None => "pending (AEM or interpolation degree absent)".to_string(),
        }
    );
    match com {
        Some(com) => println!(
            "rosetta_od: antenna CoM body [{:+.4}, {:+.4}, {:+.4}] m",
            com[0], com[1], com[2]
        ),
        None => {
            println!("rosetta_od: antenna CoM pending — com.ascii carries no bracket at perigee")
        }
    }
    match hga {
        Some([elevation, azimuth]) => println!(
            "rosetta_od: antenna hga elevation {:.6} rad ({:.3} deg) · azimuth {:.6} rad ({:.3} deg)",
            elevation,
            elevation.to_degrees(),
            azimuth,
            azimuth.to_degrees()
        ),
        None => {
            println!("rosetta_od: antenna hga pending — hga.ascii carries no bracket at perigee")
        }
    }
    for (label, centre) in [("LGAF", lga_f), ("LGAR", lga_r), ("HGA", hga_phase)] {
        match (centre, com, los_body) {
            (Some(centre), Some(com), Some(los)) => {
                let delta = [centre[0] - com[0], centre[1] - com[1], centre[2] - com[2]];
                let projection = delta[0] * los[0] + delta[1] * los[1] + delta[2] * los[2];
                println!(
                    "rosetta_od: antenna {label} phase centre {:+.4} m projection on the line of sight",
                    projection
                );
            }
            (None, _, _) => {
                println!("rosetta_od: antenna {label} phase centre pending — not supplied")
            }
            _ => println!(
                "rosetta_od: antenna {label} phase centre pending — CoM or body line of sight absent"
            ),
        }
    }
    Some(())
}

fn check_media(package: &Path) -> Option<()> {
    let lsk = embedded_lsk()?;
    let tropo = load_tropo(package);
    let adjustments = load_ionosphere(package);
    if tropo.is_none() {
        println!("rosetta_od: media — no METEO TDM; dry and wet stay pending");
    }
    let mut observations = 0usize;
    let mut dry_present = 0usize;
    let mut wet_present = 0usize;
    let mut iono_present = 0usize;
    let mut iono_pending = 0usize;
    let mut station_absent = 0usize;
    for path in tdm_files(package) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(parsed) = tdm::parse_tdm(&text) else {
            continue;
        };
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("<unnamed>")
            .to_string();
        for block in &parsed.blocks {
            let Some(station_name) = block.meta.participant_1.clone() else {
                station_absent += block.observations.len();
                continue;
            };
            let complex = station_complex(&station_name);
            for observation in &block.observations {
                observations += 1;
                let Some(label) = parse_iso_tdb(&observation.time, &lsk) else {
                    continue;
                };
                let terms = match &tropo {
                    Some(series) => series.at(label),
                    None => tdm::MediaTerms::default(),
                };
                let unix = lsk.tdb_to_unix(label);
                let iono = match (complex, unix) {
                    (Some(code), Some(unix)) => iono_at(&adjustments, code, unix),
                    _ => None,
                };
                if terms.dry_m.is_some() {
                    dry_present += 1;
                }
                if terms.wet_m.is_some() {
                    wet_present += 1;
                }
                match iono {
                    Some(_) => iono_present += 1,
                    None => iono_pending += 1,
                }
                let dry = match terms.dry_m {
                    Some(value) => format!("{value:.6} m"),
                    None => "pending".to_string(),
                };
                let wet = match terms.wet_m {
                    Some(value) => format!("{value:.6} m"),
                    None => "pending".to_string(),
                };
                let iono_text = match iono {
                    Some(value) => format!("{value:+.6} csp"),
                    None => match complex {
                        Some(code) => format!("pending (DSN {code})"),
                        None => "pending (complex unnamed)".to_string(),
                    },
                };
                println!(
                    "rosetta_od: media {file} {station_name} {}_{} label {} — dry {dry} · wet {wet} · iono {iono_text}",
                    observation.name, observation.link, observation.time
                );
            }
        }
    }
    println!(
        "rosetta_od: media {observations} observation(s) — dry {dry_present}, wet {wet_present}; iono {iono_present} in the CSP window, {iono_pending} pending; {station_absent} observation(s) without a station; the metre conversion of the ionosphere is absent (VTEC series)"
    );
    Some(())
}

fn check_forces(package: &Path, earth_path: &Path, gravity_path: &Path) -> Option<()> {
    let ephemerides = load_ephemeris(earth_path)?;
    let body_name = body_of_ephemeris_asset(earth_path.to_str()?)?;
    let gravity_bytes = std::fs::read(gravity_path).ok()?;
    let model = gfc::GfcModel::from_bytes(&gravity_bytes)?.truncated(64)?;
    let text = std::fs::read_to_string(package.join("ros.oem")).ok()?;
    let segments = oem::parse_oem(&text)?;
    let oem_center = body_name.to_ascii_uppercase();
    let points = oem::positions_in_center(&segments, &oem_center);
    let mut perigee: Option<(f64, f64, [f64; 3])> = None;
    for point in &points {
        let radius = (point.position_km[0] * point.position_km[0]
            + point.position_km[1] * point.position_km[1]
            + point.position_km[2] * point.position_km[2])
            .sqrt();
        if perigee.is_none_or(|(best, _, _)| radius < best) {
            perigee = Some((radius, point.seconds, point.position_km));
        }
    }
    let (radius_km, seconds, relative_km) = perigee?;
    let earth_m = body_barycenter_position(&body_name, seconds, &ephemerides)?;
    let barycentric_km = [
        relative_km[0] + earth_m[0] / 1000.0,
        relative_km[1] + earth_m[1] / 1000.0,
        relative_km[2] + earth_m[2] / 1000.0,
    ];
    let (fixed_x, fixed_y, fixed_z) = icrs_to_body_fixed(
        barycentric_km[0] * 1000.0,
        barycentric_km[1] * 1000.0,
        barycentric_km[2] * 1000.0,
        seconds,
        &body_name,
        &ephemerides,
    )?;
    let radius_m = (fixed_x * fixed_x + fixed_y * fixed_y + fixed_z * fixed_z).sqrt();
    let colatitude = (fixed_z / radius_m).clamp(-1.0, 1.0).acos().to_degrees();
    let longitude = fixed_y.atan2(fixed_x).to_degrees();
    let back = body_fixed_vector_to_icrs(
        &body_name,
        [fixed_x, fixed_y, fixed_z],
        seconds,
        &ephemerides,
    )?;
    let round_trip_m = ((back[0] - barycentric_km[0] * 1000.0).powi(2)
        + (back[1] - barycentric_km[1] * 1000.0).powi(2)
        + (back[2] - barycentric_km[2] * 1000.0).powi(2))
    .sqrt();
    let acceleration = model
        .acceleration(radius_m, colatitude, longitude)
        .map(|a| {
            let magnitude = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
            (magnitude, a)
        })?;
    let mjd2000 = seconds / 86_400.0 + 51_544.5;
    let srp = std::fs::read_to_string(package.join("AUXILIARY_data/srp.ascii"))
        .ok()
        .and_then(|text| aux::parse_aux(&text))
        .and_then(|file| aux::interpolate_at(&file, mjd2000))
        .map(|(values, _, _)| values);
    let albedo = std::fs::read_to_string(package.join("AUXILIARY_data/alb.ascii"))
        .ok()
        .and_then(|text| aux::parse_aux(&text))
        .and_then(|file| aux::interpolate_at(&file, mjd2000))
        .map(|(values, _, _)| values);
    println!(
        "rosetta_od: forces perigee {seconds:.3} s (MJD2000 {mjd2000:.5}) · radius {radius_km:.3} km · body-fixed r {:.3} km, colat {colatitude:.3}°, lon {longitude:.3}°",
        radius_m / 1000.0
    );
    println!(
        "rosetta_od: forces rotation round trip {round_trip_m:.6} m — body-fixed and back through the same chain"
    );
    println!(
        "rosetta_od: forces gravity {:.6e} m/s² (x {:.6e}, y {:.6e}, z {:.6e})",
        acceleration.0, acceleration.1[0], acceleration.1[1], acceleration.1[2]
    );
    match srp {
        Some(values) if values.len() >= 3 => {
            let magnitude =
                (values[0] * values[0] + values[1] * values[1] + values[2] * values[2]).sqrt();
            println!(
                "rosetta_od: forces srp {:.6e} m/s² (x {:.6e}, y {:.6e}, z {:.6e})",
                magnitude * 1000.0,
                values[0] * 1000.0,
                values[1] * 1000.0,
                values[2] * 1000.0
            );
        }
        _ => println!("rosetta_od: forces srp pending"),
    }
    match albedo {
        Some(values) if values.len() >= 3 => {
            let magnitude =
                (values[0] * values[0] + values[1] * values[1] + values[2] * values[2]).sqrt();
            println!(
                "rosetta_od: forces albedo {:.6e} m/s² (x {:.6e}, y {:.6e}, z {:.6e})",
                magnitude * 1000.0,
                values[0] * 1000.0,
                values[1] * 1000.0,
                values[2] * 1000.0
            );
        }
        _ => println!("rosetta_od: forces albedo pending"),
    }
    println!(
        "rosetta_od: forces thermal pending — the srp.ascii carries the SRP acceleration, not a separated thermal term"
    );
    Some(())
}

fn check_propagation(package: &Path, earth_path: &Path, planets_dir: &Path) -> Option<()> {
    let ephemerides = load_ephemeris(earth_path)?;
    let body_name = body_of_ephemeris_asset(earth_path.to_str()?)?;
    let mut eph = ephemerides.clone();
    let mut planets = Vec::new();
    let mut names: Vec<String> = std::fs::read_dir(planets_dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|f| f.strip_prefix("ephemeris_"))
                .and_then(|f| f.strip_suffix(".bin"))
                .map(str::to_string)
        })
        .collect();
    names.sort();
    for name in names {
        let path = planets_dir.join(format!("ephemeris_{name}.bin"));
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(parsed) = parse_ephemeris_binary(&bytes) else {
            continue;
        };
        let props = parsed.props.as_ref();
        let Some(gm) = props
            .and_then(|p| p.gm)
            .filter(|g| g.is_finite() && *g > 0.0)
        else {
            continue;
        };
        let j2 = props
            .and_then(|p| p.j2)
            .filter(|v| v.is_finite() && *v > 0.0);
        let radius_m = props.map(|p| p.radius_m);
        eph.insert(name.clone(), parsed);
        planets.push(odp::PointMass {
            name,
            gm_m3_s2: gm,
            j2,
            radius_m: if j2.is_some() { radius_m } else { None },
        });
    }
    if planets.is_empty() {
        println!(
            "rosetta_od: propagation absent — {} carries no planet ephemerides",
            planets_dir.display()
        );
        return None;
    }
    let text = std::fs::read_to_string(package.join("ros.oem")).ok()?;
    let segments = oem::parse_oem(&text)?;
    let center = body_name.to_ascii_uppercase();
    let points = oem::positions_in_center(&segments, &center);
    let (perigee_index, _) = points.iter().enumerate().min_by(|a, b| {
        let ra = norm3(a.1.position_km);
        let rb = norm3(b.1.position_km);
        ra.total_cmp(&rb)
    })?;
    let start = &points[perigee_index];
    let start_earth = body_barycenter_position(&body_name, start.seconds, &eph)?;
    let start_earth_velocity = body_barycenter_velocity(&body_name, start.seconds, &eph)?;
    let mut state = [
        start.position_km[0] * 1000.0 + start_earth[0],
        start.position_km[1] * 1000.0 + start_earth[1],
        start.position_km[2] * 1000.0 + start_earth[2],
        start.velocity_km_s[0] * 1000.0 + start_earth_velocity[0],
        start.velocity_km_s[1] * 1000.0 + start_earth_velocity[1],
        start.velocity_km_s[2] * 1000.0 + start_earth_velocity[2],
    ];
    let accel =
        |t: f64, r: [f64; 3]| odp::n_body_accel(r, t, &planets, &eph).unwrap_or([f64::NAN; 3]);
    let mut t = start.seconds;
    let horizon = start.seconds + 6.0 * 3600.0;
    let mut worst: Option<(f64, f64)> = None;
    let mut compared = 0usize;
    let mut final_delta = 0.0;
    for point in points.iter().skip(perigee_index + 1) {
        if point.seconds > horizon {
            break;
        }
        while t < point.seconds {
            let step = (point.seconds - t).min(4.0);
            state = odp::rk4_accel_step(state, t, step, &accel);
            if !state.iter().all(|value| value.is_finite()) {
                println!(
                    "rosetta_od: propagation absent — the state left the finite range at {t:.3} s"
                );
                return None;
            }
            t += step;
        }
        let earth = body_barycenter_position(&body_name, point.seconds, &eph)?;
        let model = [
            state[0] - earth[0],
            state[1] - earth[1],
            state[2] - earth[2],
        ];
        let delta_km = norm3([
            model[0] - point.position_km[0] * 1000.0,
            model[1] - point.position_km[1] * 1000.0,
            model[2] - point.position_km[2] * 1000.0,
        ]) / 1000.0;
        compared += 1;
        final_delta = delta_km;
        if worst.is_none_or(|(value, _)| delta_km > value) {
            worst = Some((delta_km, point.seconds - start.seconds));
        }
    }
    let (worst_km, worst_after_s) = worst?;
    println!(
        "rosetta_od: propagation {compared} point(s) over {:.1} h · planets {} · max |dr| {:.3} km after {:.0} s · final {:.3} km",
        (t - start.seconds) / 3600.0,
        planets.len(),
        worst_km,
        worst_after_s,
        final_delta
    );
    Some(())
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

struct Tally {
    observations: usize,
    solved: usize,
    absent_time: usize,
    absent_station: usize,
    absent_state: usize,
    low: f64,
    high: f64,
}

impl Tally {
    fn new() -> Self {
        Self {
            observations: 0,
            solved: 0,
            absent_time: 0,
            absent_station: 0,
            absent_state: 0,
            low: f64::INFINITY,
            high: f64::NEG_INFINITY,
        }
    }
}

fn check_lighttime(
    package: &Path,
    earth_path: Option<&Path>,
    stations_path: Option<&Path>,
) -> Option<Tally> {
    let Some(earth_path) = earth_path else {
        println!(
            "rosetta_od: lighttime absent — no --earth: the station has no ICRS address, and the geocentric substitute is not taken"
        );
        return None;
    };
    let Some(stations_path) = stations_path else {
        println!(
            "rosetta_od: lighttime absent — no --stations: the compiled station table is the station's address"
        );
        return None;
    };
    let stations = load_stations(stations_path)?;
    let ephemerides = load_ephemeris(earth_path)?;
    let oem_path = package.join("ros.oem");
    let text = std::fs::read_to_string(&oem_path).ok()?;
    let segments = oem::parse_oem(&text)?;
    let center = segments.first().map(|s| s.center_name.clone())?;
    let barycentric = center.to_ascii_uppercase().contains("BARYCENTER");
    let center_body = center.to_ascii_lowercase();
    let points = oem::positions_in_center(&segments, &center);
    if points.is_empty() {
        return None;
    }
    let lsk = embedded_lsk()?;
    let mut tally = Tally::new();
    for path in tdm_files(package) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(parsed) = tdm::parse_tdm(&text) else {
            continue;
        };
        let file = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("<unnamed>")
            .to_string();
        for block in &parsed.blocks {
            let Some(station_name) = block.meta.participant_1.clone() else {
                tally.absent_station += block.observations.len();
                continue;
            };
            let Some(reference) = block.meta.timetag_reference() else {
                tally.absent_time += block.observations.len();
                continue;
            };
            let Some(station) = stations.get(&station_name) else {
                tally.absent_station += block.observations.len();
                continue;
            };
            let declared = block
                .meta
                .timetag_ref
                .as_deref()
                .unwrap_or("<absent, read as RECEIVE>");
            for observation in &block.observations {
                tally.observations += 1;
                let Some(label) = parse_iso_tdb(&observation.time, &lsk) else {
                    tally.absent_time += 1;
                    continue;
                };
                let Some(position) = station_position(station, label, &ephemerides) else {
                    tally.absent_state += 1;
                    continue;
                };
                let station_km = [
                    position[0] / 1000.0,
                    position[1] / 1000.0,
                    position[2] / 1000.0,
                ];
                let target = |t: f64| {
                    target_state(&points, t, &center_body, Some(&ephemerides), barycentric)
                };
                let Some(solution) =
                    tdm::observation_light_time(label, reference, station_km, target)
                else {
                    tally.absent_state += 1;
                    println!(
                        "rosetta_od: lighttime {file} {station_name} {}_{} label {} — state absent",
                        observation.name, observation.link, observation.time
                    );
                    continue;
                };
                tally.solved += 1;
                tally.low = tally.low.min(solution.state_minus_label_s);
                tally.high = tally.high.max(solution.state_minus_label_s);
                println!(
                    "rosetta_od: lighttime {file} {station_name} {}_{} label {} — state minus label {:+.6} s · range {:.3} km · ref {declared}",
                    observation.name,
                    observation.link,
                    observation.time,
                    solution.state_minus_label_s,
                    solution.range_km
                );
            }
        }
    }
    let frame = format!(
        "ICRS barycentric (OEM {center}), station from the compiled reference table, rotation through ephemeris_earth.bin"
    );
    println!(
        "rosetta_od: lighttime {} observation(s) — {} solved, {} label absent, {} station absent, {} state absent; state minus label {:.6} .. {:.6} s; frame {frame}",
        tally.observations,
        tally.solved,
        tally.absent_time,
        tally.absent_station,
        tally.absent_state,
        tally.low,
        tally.high
    );
    Some(tally)
}

const GRAVITY_FIT_DEGREE: u32 = 64;
const IONO_CALIBRATION_HZ: f64 = 2.295e9;
const TROPO_MAPPING_CONVENTION: &str = "one-way slant delay = zenith delay / sin(elevation), plane-parallel geometric mapping; the VMF3 a-coefficient product is not local, so the zenith samples from METEO (ESTRACK) or ATC (DSN) are mapped by the geometric sine";
const ANTENNA_PHASE_SOURCE: &str = "ESA-RO-FD-DP-0001 sections 5.1.1 and 5.2: LGAF (0.95, 0, 3.09) m, LGAR (-1.16, -0.5, -0.09) m, HGA rotation origin (2.15153, 0, 0.08) m, HGA phase centre (0, 0, -1.3045) m from the rotation origin";
const STATION_DELAY_CONVENTION: &str = "ESA-RO-FD-DP-0001 section 4.3: ESTRACK RANGE CORRECTION_RANGE already carries the New Norcia long-loop station range calibration and the TDM declares no TRANSMIT_DELAY/RECEIVE_DELAY, so an absent station delay adds no separate term; DSN range blocks declare both delays and both are added";
const LGA_F_PHASE_BODY_M: [f64; 3] = [0.95, 0.0, 3.09];
const LGA_R_PHASE_BODY_M: [f64; 3] = [-1.16, -0.5, -0.09];
const HGA_ORIGIN_BODY_M: [f64; 3] = [2.15153, 0.0, 0.08];
const HGA_PHASE_ROT_BODY_M: [f64; 3] = [0.0, 0.0, -1.3045];

struct AuxRows {
    times: Vec<f64>,
    rows: Vec<Vec<f64>>,
}

impl AuxRows {
    fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let file = aux::parse_aux(&text)?;
        let mut pairs: Vec<(f64, Vec<f64>)> = Vec::new();
        for block in &file.blocks {
            for record in &block.records {
                if record.len() < 2 {
                    continue;
                }
                let t = record[0];
                if !t.is_finite() {
                    continue;
                }
                pairs.push((t, record[1..].to_vec()));
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut times: Vec<f64> = Vec::new();
        let mut rows: Vec<Vec<f64>> = Vec::new();
        for (t, row) in pairs {
            if let Some(last) = times.last().copied()
                && (last - t).abs() <= 1.0e-12
            {
                *rows.last_mut()? = row;
            } else {
                times.push(t);
                rows.push(row);
            }
        }
        if times.len() < 2 {
            return None;
        }
        Some(Self { times, rows })
    }

    fn at<const N: usize>(&self, mjd2000: f64) -> Option<[f64; N]> {
        let first = *self.times.first()?;
        let last = *self.times.last()?;
        if !mjd2000.is_finite() || mjd2000 < first || mjd2000 > last {
            return None;
        }
        if mjd2000 == first {
            return array_from_row::<N>(self.rows.first()?);
        }
        if mjd2000 == last {
            return array_from_row::<N>(self.rows.last()?);
        }
        let right = self.times.partition_point(|t| *t < mjd2000);
        let left = right - 1;
        let span = self.times[right] - self.times[left];
        if span <= 0.0 {
            return None;
        }
        let w = (mjd2000 - self.times[left]) / span;
        let a = self.rows[left].as_slice();
        let b = self.rows[right].as_slice();
        let mut out = [0.0f64; N];
        for (index, slot) in out.iter_mut().enumerate() {
            let av = *a.get(index)?;
            let bv = *b.get(index)?;
            *slot = av + (bv - av) * w;
        }
        if out.iter().all(|value| value.is_finite()) {
            Some(out)
        } else {
            None
        }
    }
}

fn array_from_row<const N: usize>(row: &[f64]) -> Option<[f64; N]> {
    let mut out = [0.0f64; N];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = *row.get(index)?;
    }
    if out.iter().all(|value| value.is_finite()) {
        Some(out)
    } else {
        None
    }
}

struct TxSeries {
    points: Vec<(f64, f64)>,
}

impl TxSeries {
    fn from_tdm(tdm: &tdm::Tdm, lsk: &LeapSeconds) -> Self {
        let mut points: Vec<(f64, f64)> = Vec::new();
        for observation in tdm::observations(tdm) {
            if observation.name != "TRANSMIT_FREQ" {
                continue;
            }
            let Some(t) = parse_iso_tdb(&observation.time, lsk) else {
                continue;
            };
            if observation.value.is_finite() && observation.value > 0.0 {
                points.push((t, observation.value));
            }
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut dedup: Vec<(f64, f64)> = Vec::new();
        for (t, value) in points {
            if let Some(last) = dedup.last_mut()
                && (last.0 - t).abs() <= 1.0e-9
            {
                last.1 = value;
            } else {
                dedup.push((t, value));
            }
        }
        Self { points: dedup }
    }

    fn at(&self, t: f64) -> Option<f64> {
        let first = self.points.first()?;
        let last = self.points.last()?;
        if t < first.0 || !t.is_finite() {
            return None;
        }
        if t >= last.0 {
            return Some(last.1);
        }
        let right = self.points.partition_point(|p| p.0 < t);
        if right == 0 {
            return None;
        }
        let left = right - 1;
        let (t0, f0) = self.points[left];
        let (t1, f1) = self.points[right];
        if t1 <= t0 {
            return Some(f1);
        }
        let w = (t - t0) / (t1 - t0);
        Some(f0 + (f1 - f0) * w)
    }
}

struct CarrierSegment {
    station: String,
    from: f64,
    to: f64,
    down_hz: f64,
    ratio: f64,
}

fn append_carrier_segments(parsed: &tdm::Tdm, lsk: &LeapSeconds, out: &mut Vec<CarrierSegment>) {
    for block in &parsed.blocks {
        let Some(station) = block.meta.participant_1.clone() else {
            continue;
        };
        let (Some(down_hz), Some(num), Some(den)) = (
            block.meta.freq_offset,
            block.meta.turnaround_numerator,
            block.meta.turnaround_denominator,
        ) else {
            continue;
        };
        if !down_hz.is_finite() || down_hz <= 0.0 || num <= 0.0 || den <= 0.0 {
            continue;
        }
        let (Some(from), Some(to)) = (
            parse_iso_tdb(&block.meta.start_time, lsk),
            parse_iso_tdb(&block.meta.stop_time, lsk),
        ) else {
            continue;
        };
        out.push(CarrierSegment {
            station,
            from,
            to,
            down_hz,
            ratio: num / den,
        });
    }
}

fn count_tracking_observations(parsed: &tdm::Tdm) -> usize {
    parsed
        .blocks
        .iter()
        .map(|block| {
            block
                .observations
                .iter()
                .filter(|observation| {
                    observation.name == "RANGE" || observation.name == "RECEIVE_FREQ"
                })
                .count()
        })
        .sum()
}

fn carrier_from_segments(segments: &[CarrierSegment], station: &str, t: f64) -> Option<(f64, f64)> {
    segments
        .iter()
        .find(|segment| segment.station == station && t >= segment.from && t <= segment.to)
        .map(|segment| (segment.down_hz / segment.ratio, segment.down_hz))
}

#[derive(Clone, Copy)]
enum AntennaKind {
    Hga,
    LgaF,
    LgaR,
}

struct AntennaModel {
    lga_f_body_m: [f64; 3],
    lga_r_body_m: [f64; 3],
    hga_origin_body_m: [f64; 3],
    hga_rot_body_m: [f64; 3],
    hga_fixed_body_m: Option<[f64; 3]>,
    schedule: Vec<(f64, f64, AntennaKind)>,
    attitude_nodes: Vec<(f64, [f64; 4])>,
    attitude_degree: usize,
    hga: AuxRows,
    com: AuxRows,
}

impl AntennaModel {
    fn load(
        package: &Path,
        lsk: &LeapSeconds,
        lga_f: Option<[f64; 3]>,
        lga_r: Option<[f64; 3]>,
        hga_fixed: Option<[f64; 3]>,
    ) -> Option<Self> {
        let aem_text = std::fs::read_to_string(package.join("ros.aem")).ok()?;
        let attitude = aem::parse_aem(&aem_text)?;
        let attitude_degree = attitude
            .iter()
            .find_map(|segment| segment.interpolation_degree)
            .map(|d| d as usize)?;
        let mut attitude_nodes: Vec<(f64, [f64; 4])> = Vec::new();
        for segment in &attitude {
            for record in &segment.records {
                let Some(t) = omegaflow::archivar::parse_iso_tdb_label(&record.time) else {
                    continue;
                };
                let Some(q) = record.quaternion_qc_last() else {
                    continue;
                };
                attitude_nodes.push((t, q));
            }
        }
        attitude_nodes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut unique_nodes: Vec<(f64, [f64; 4])> = Vec::new();
        for (time, quaternion) in attitude_nodes {
            if let Some(last) = unique_nodes.last_mut()
                && (last.0 - time).abs() <= 1.0e-9
            {
                last.1 = quaternion;
            } else {
                unique_nodes.push((time, quaternion));
            }
        }
        let mut attitude_nodes = unique_nodes;
        for index in 1..attitude_nodes.len() {
            let previous = attitude_nodes[index - 1].1;
            let current = attitude_nodes[index].1;
            let dot = previous[0] * current[0]
                + previous[1] * current[1]
                + previous[2] * current[2]
                + previous[3] * current[3];
            if dot < 0.0 {
                attitude_nodes[index].1 = [-current[0], -current[1], -current[2], -current[3]];
            }
        }
        let hga = AuxRows::load(&package.join("AUXILIARY_data/hga.ascii"))?;
        let com = AuxRows::load(&package.join("AUXILIARY_data/com.ascii"))?;
        let t = |stamp: &str| parse_iso_tdb(stamp, lsk);
        let switch_hga = t("2005-03-02T12:15:00")?;
        let switch_lgaf_pre = t("2005-03-04T22:10:00")?;
        let switch_lgar_post = t("2005-03-05T04:45:00")?;
        let switch_lgaf_post = t("2005-03-05T11:37:00")?;
        let switch_lgaf_end = t("2005-03-07T04:20:00")?;
        let switch_hga_post = t("2005-03-07T10:45:00")?;
        let schedule = vec![
            (f64::NEG_INFINITY, switch_hga, AntennaKind::Hga),
            (switch_hga, switch_lgaf_pre, AntennaKind::LgaF),
            (switch_lgaf_pre, switch_lgar_post, AntennaKind::LgaR),
            (switch_lgaf_post, switch_lgaf_end, AntennaKind::LgaF),
            (switch_hga_post, f64::INFINITY, AntennaKind::Hga),
        ];
        Some(Self {
            lga_f_body_m: lga_f.unwrap_or(LGA_F_PHASE_BODY_M),
            lga_r_body_m: lga_r.unwrap_or(LGA_R_PHASE_BODY_M),
            hga_origin_body_m: HGA_ORIGIN_BODY_M,
            hga_rot_body_m: HGA_PHASE_ROT_BODY_M,
            hga_fixed_body_m: hga_fixed,
            schedule,
            attitude_nodes,
            attitude_degree,
            hga,
            com,
        })
    }

    fn quaternion_at(&self, tdb: f64) -> Option<[f64; 4]> {
        let nodes = &self.attitude_nodes;
        if nodes.len() < 2 || !tdb.is_finite() {
            return None;
        }
        let right = nodes.partition_point(|(t, _)| *t < tdb);
        let pivot = if right == 0 {
            0
        } else if right >= nodes.len() {
            nodes.len() - 1
        } else if (nodes[right].0 - tdb).abs() < (nodes[right - 1].0 - tdb).abs() {
            right
        } else {
            right - 1
        };
        if self.attitude_degree == 0 {
            return None;
        }
        let degree = self.attitude_degree;
        let half = degree / 2;
        let start = pivot
            .saturating_sub(half)
            .min(nodes.len().saturating_sub(degree + 1));
        let end = (start + degree + 1).min(nodes.len());
        let window = &nodes[start..end];
        let mut out = [0.0f64; 4];
        for (index, (t_i, q_i)) in window.iter().enumerate() {
            let mut weight = 1.0;
            for (other, (t_j, _)) in window.iter().enumerate() {
                if other == index {
                    continue;
                }
                let divisor = t_i - t_j;
                if divisor == 0.0 {
                    return None;
                }
                weight *= (tdb - t_j) / divisor;
            }
            for component in 0..4 {
                out[component] += weight * q_i[component];
            }
        }
        let norm = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2] + out[3] * out[3]).sqrt();
        if !norm.is_finite() || norm <= 0.0 {
            return None;
        }
        Some([out[0] / norm, out[1] / norm, out[2] / norm, out[3] / norm])
    }

    fn kind_at(&self, tdb: f64) -> Option<AntennaKind> {
        self.schedule
            .iter()
            .find(|(from, to, _)| tdb >= *from && (tdb < *to || *to == f64::INFINITY))
            .map(|(_, _, kind)| *kind)
    }

    fn hga_phase_body(&self, elevation: f64, azimuth: f64) -> [f64; 3] {
        let (sd, cd) = elevation.sin_cos();
        let (sa, ca) = azimuth.sin_cos();
        let rot = [
            [cd * ca, -cd * sa, sd],
            [sa, ca, 0.0],
            [-sd * ca, sd * sa, cd],
        ];
        let p = self.hga_rot_body_m;
        let rotated = [
            rot[0][0] * p[0] + rot[0][1] * p[1] + rot[0][2] * p[2],
            rot[1][0] * p[0] + rot[1][1] * p[1] + rot[1][2] * p[2],
            rot[2][0] * p[0] + rot[2][1] * p[1] + rot[2][2] * p[2],
        ];
        [
            self.hga_origin_body_m[0] + rotated[0],
            self.hga_origin_body_m[1] + rotated[1],
            self.hga_origin_body_m[2] + rotated[2],
        ]
    }

    fn offset_icrs_km(&self, tdb: f64) -> Option<[f64; 3]> {
        let kind = self.kind_at(tdb)?;
        let mjd2000 = tdb / 86_400.0 + 0.5;
        let com = self.com.at::<3>(mjd2000)?;
        let phase_body = match kind {
            AntennaKind::LgaF => self.lga_f_body_m,
            AntennaKind::LgaR => self.lga_r_body_m,
            AntennaKind::Hga => match self.hga_fixed_body_m {
                Some(value) => value,
                None => {
                    let angles = self.hga.at::<2>(mjd2000)?;
                    self.hga_phase_body(angles[0], angles[1])
                }
            },
        };
        let delta_body = [
            phase_body[0] - com[0],
            phase_body[1] - com[1],
            phase_body[2] - com[2],
        ];
        let q = self.quaternion_at(tdb)?;
        let r = aem::body_to_reference(q);
        let delta_icrs = [
            r[0][0] * delta_body[0] + r[0][1] * delta_body[1] + r[0][2] * delta_body[2],
            r[1][0] * delta_body[0] + r[1][1] * delta_body[1] + r[1][2] * delta_body[2],
            r[2][0] * delta_body[0] + r[2][1] * delta_body[1] + r[2][2] * delta_body[2],
        ];
        if delta_icrs.iter().all(|value| value.is_finite()) {
            Some([
                delta_icrs[0] / 1000.0,
                delta_icrs[1] / 1000.0,
                delta_icrs[2] / 1000.0,
            ])
        } else {
            None
        }
    }
}

fn rotate_body_vector_to_icrs(
    body: &str,
    vector: [f64; 3],
    tdb: f64,
    ephemerides: &HashMap<String, BodyEphemeris>,
) -> Option<[f64; 3]> {
    body_fixed_direction_to_icrs(body, vector, tdb, ephemerides)
}

#[derive(Clone, Copy)]
enum FitKind {
    Range {
        raw: f64,
        unit_seconds: f64,
        modulus: Option<f64>,
        correction_range: Option<f64>,
        transponder_s: f64,
        station_delay_s: Option<f64>,
        reference: tdm::TimetagRef,
    },
    Doppler {
        measured_hz: f64,
        freq_offset: f64,
        turn_num: f64,
        turn_den: f64,
        interval_s: f64,
        ref_kind: u8,
        tx_file: Option<usize>,
    },
}

struct FitObs {
    time_tdb: f64,
    time_unix: f64,
    station: Arc<str>,
    kind: FitKind,
    phase_offset_icrs_km: [f64; 3],
    carrier_hz: Option<(f64, f64)>,
}

struct BuildTally {
    total: usize,
    absent_time: usize,
    absent_station: usize,
    absent_meta: usize,
    absent_carrier: usize,
    absent_transponder: usize,
    absent_antenna: usize,
    absent_correction: usize,
    absent_station_delay: usize,
}

fn select_transponder(
    meta: &tdm::TdmMeta,
    override_all: Option<f64>,
    override_x: Option<f64>,
    override_s: Option<f64>,
) -> Option<f64> {
    if let Some(value) = override_all {
        return Some(value);
    }
    if let Some(value) = meta.transponder_delay_s {
        return Some(value);
    }
    let tx = meta.transmit_band.as_deref().map(str::to_ascii_uppercase);
    let rx = meta
        .receive_band
        .as_deref()
        .map(str::to_ascii_uppercase)
        .or_else(|| tx.clone());
    match (tx.as_deref(), rx.as_deref()) {
        (Some("X"), Some("X")) => override_x,
        (Some("S"), Some("S")) => override_s,
        _ => None,
    }
}

fn build_fit_observations(
    package: &Path,
    lsk: &LeapSeconds,
    stations: &HashMap<String, Station>,
    antenna: &AntennaModel,
    trans_override: Option<f64>,
    trans_x: Option<f64>,
    trans_s: Option<f64>,
) -> (Vec<FitObs>, Vec<TxSeries>, BuildTally) {
    let mut valid_paths: Vec<PathBuf> = Vec::new();
    let mut tx_series: Vec<TxSeries> = Vec::new();
    let mut segments: Vec<CarrierSegment> = Vec::new();
    let mut total_observations = 0usize;
    for path in tdm_files(package) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(parsed) = tdm::parse_tdm(&text) else {
            continue;
        };
        drop(text);
        total_observations += count_tracking_observations(&parsed);
        append_carrier_segments(&parsed, lsk, &mut segments);
        tx_series.push(TxSeries::from_tdm(&parsed, lsk));
        valid_paths.push(path);
    }
    let mut out = Vec::with_capacity(total_observations);
    let mut tally = BuildTally {
        total: 0,
        absent_time: 0,
        absent_station: 0,
        absent_meta: 0,
        absent_carrier: 0,
        absent_transponder: 0,
        absent_antenna: 0,
        absent_correction: 0,
        absent_station_delay: 0,
    };
    for (file_index, path) in valid_paths.iter().enumerate() {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let Some(parsed) = tdm::parse_tdm(&text) else {
            continue;
        };
        drop(text);
        let file_tx = &tx_series[file_index];
        for block in &parsed.blocks {
            let Some(station_name) = block.meta.participant_1.clone() else {
                tally.absent_station += block.observations.len();
                continue;
            };
            let station_arc: Arc<str> = Arc::from(station_name.as_str());
            for observation in &block.observations {
                if observation.name != "RANGE" && observation.name != "RECEIVE_FREQ" {
                    continue;
                }
                tally.total += 1;
                if !stations.contains_key(&station_name) {
                    tally.absent_station += 1;
                    continue;
                }
                let Some(time_unix) = omegaflow::archivar::parse_iso_unix(&observation.time) else {
                    tally.absent_time += 1;
                    continue;
                };
                let Some(time_tdb) = parse_iso_tdb(&observation.time, lsk) else {
                    tally.absent_time += 1;
                    continue;
                };
                let Some(phase_offset_icrs_km) = antenna.offset_icrs_km(time_tdb) else {
                    tally.absent_antenna += 1;
                    continue;
                };
                if observation.name == "RANGE" {
                    let Some(unit) = block.meta.range_unit() else {
                        tally.absent_meta += 1;
                        continue;
                    };
                    let ratio = match (
                        block.meta.turnaround_numerator,
                        block.meta.turnaround_denominator,
                    ) {
                        (Some(num), Some(den)) if num > 0.0 && den > 0.0 => Some(num / den),
                        _ => None,
                    };
                    let carrier = match file_tx.at(time_tdb) {
                        Some(up) => (Some(up), ratio.map(|r| up * r)),
                        None => match carrier_from_segments(&segments, &station_name, time_tdb) {
                            Some((up, down)) => (Some(up), Some(down)),
                            None => (None, None),
                        },
                    };
                    let unit_seconds = match unit {
                        tdm::RangeUnit::Seconds => Some(1.0),
                        tdm::RangeUnit::Ru => {
                            let band = block.meta.transmit_band.as_deref();
                            let up = carrier.0;
                            match (band, up) {
                                (Some(band), Some(hz)) => tdm::range_unit_seconds(band, hz),
                                _ => None,
                            }
                        }
                    };
                    let Some(unit_seconds) = unit_seconds else {
                        tally.absent_carrier += 1;
                        continue;
                    };
                    let Some(transponder_s) =
                        select_transponder(&block.meta, trans_override, trans_x, trans_s)
                    else {
                        tally.absent_transponder += 1;
                        continue;
                    };
                    let Some(reference) = block.meta.timetag_reference() else {
                        tally.absent_meta += 1;
                        continue;
                    };
                    if block.meta.correction_range.is_none() {
                        tally.absent_correction += 1;
                    }
                    let station_delay_s =
                        match (block.meta.transmit_delay_s, block.meta.receive_delay_s) {
                            (Some(transmit), Some(receive)) => Some(transmit + receive),
                            _ => {
                                tally.absent_station_delay += 1;
                                None
                            }
                        };
                    let carrier_hz = match (carrier.0, carrier.1) {
                        (Some(up), Some(down)) if up > 0.0 && down > 0.0 => Some((up, down)),
                        _ => None,
                    };
                    out.push(FitObs {
                        time_tdb,
                        time_unix,
                        station: Arc::clone(&station_arc),
                        kind: FitKind::Range {
                            raw: observation.value,
                            unit_seconds,
                            modulus: block.meta.range_modulus,
                            correction_range: block.meta.correction_range,
                            transponder_s,
                            station_delay_s,
                            reference,
                        },
                        phase_offset_icrs_km,
                        carrier_hz,
                    });
                } else {
                    let (Some(freq_offset), Some(num), Some(den)) = (
                        block.meta.freq_offset,
                        block.meta.turnaround_numerator,
                        block.meta.turnaround_denominator,
                    ) else {
                        tally.absent_meta += 1;
                        continue;
                    };
                    if freq_offset <= 0.0 || num <= 0.0 || den <= 0.0 {
                        tally.absent_meta += 1;
                        continue;
                    }
                    let Some(interval_s) = block.meta.integration_interval_s else {
                        tally.absent_meta += 1;
                        continue;
                    };
                    if !interval_s.is_finite() || interval_s <= 0.0 {
                        tally.absent_meta += 1;
                        continue;
                    }
                    let Some(reference_text) = block.meta.integration_ref.as_deref() else {
                        tally.absent_meta += 1;
                        continue;
                    };
                    let ref_kind = match reference_text.trim().to_ascii_uppercase().as_str() {
                        "START" => 0u8,
                        "MIDDLE" => 1u8,
                        "END" => 2u8,
                        _ => {
                            tally.absent_meta += 1;
                            continue;
                        }
                    };
                    if block.meta.timetag_reference() != Some(tdm::TimetagRef::Receive) {
                        tally.absent_meta += 1;
                        continue;
                    }
                    let ratio = num / den;
                    let tx_file = if file_tx.at(time_tdb).is_some() {
                        Some(file_index)
                    } else {
                        None
                    };
                    let up_hz = file_tx.at(time_tdb).unwrap_or(freq_offset / ratio);
                    let down_hz = up_hz * ratio;
                    out.push(FitObs {
                        time_tdb,
                        time_unix,
                        station: Arc::clone(&station_arc),
                        kind: FitKind::Doppler {
                            measured_hz: observation.value,
                            freq_offset,
                            turn_num: num,
                            turn_den: den,
                            interval_s,
                            ref_kind,
                            tx_file,
                        },
                        phase_offset_icrs_km,
                        carrier_hz: Some((up_hz, down_hz)),
                    });
                }
            }
        }
    }
    (out, tx_series, tally)
}

struct MediaCsp {
    atc: HashMap<String, HashMap<String, Vec<csp::CspAdjust>>>,
    iono: HashMap<String, HashMap<String, Vec<csp::CspAdjust>>>,
}

impl MediaCsp {
    fn from_rows(atc: Vec<csp::CspAdjust>, iono: Vec<csp::CspAdjust>) -> Self {
        Self {
            atc: group_csp(atc),
            iono: group_csp(iono),
        }
    }

    fn lookup(
        map: &HashMap<String, HashMap<String, Vec<csp::CspAdjust>>>,
        complex: &str,
        part: &str,
        unix: f64,
    ) -> Option<f64> {
        map.get(complex)?
            .get(part)?
            .iter()
            .find_map(|adjustment| adjustment.at(unix))
    }

    fn atc_value(&self, complex: &str, part: &str, unix: f64) -> Option<f64> {
        Self::lookup(&self.atc, complex, part, unix)
    }

    fn iono_value(&self, complex: &str, part: &str, unix: f64) -> Option<f64> {
        Self::lookup(&self.iono, complex, part, unix)
    }
}

fn group_csp(rows: Vec<csp::CspAdjust>) -> HashMap<String, HashMap<String, Vec<csp::CspAdjust>>> {
    let mut out: HashMap<String, HashMap<String, Vec<csp::CspAdjust>>> = HashMap::new();
    for row in rows {
        let complex = row.complex.trim().to_string();
        let part = row.part.clone();
        out.entry(complex)
            .or_default()
            .entry(part)
            .or_default()
            .push(row);
    }
    out
}

fn load_fit_media(
    package: &Path,
) -> (
    Option<tdm::TropoSeries>,
    Vec<csp::CspAdjust>,
    Vec<csp::CspAdjust>,
) {
    let tropo = load_tropo(package);
    let mut atc = Vec::new();
    let mut iono = Vec::new();
    if let Ok(entries) = std::fs::read_dir(package.join("DSN_data")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.extension().is_some_and(|ext| ext == "csp") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Some(parsed) = csp::parse_csp(&text) else {
                continue;
            };
            for adjustment in parsed {
                if adjustment.part == "CHPART" {
                    iono.push(adjustment);
                } else {
                    atc.push(adjustment);
                }
            }
        }
    }
    (tropo, atc, iono)
}

struct FitContext<'a> {
    stations: &'a HashMap<String, Station>,
    tropo: &'a Option<tdm::TropoSeries>,
    media: &'a MediaCsp,
    tracks: &'a HashMap<String, StationTrack>,
    tx: &'a [TxSeries],
}

fn station_zenith_icrs(
    station: &Station,
    tdb: f64,
    ephemerides: &HashMap<String, BodyEphemeris>,
) -> Option<[f64; 3]> {
    let years = tdb / 86_400.0 / 365.25 + 2000.0;
    let dt = years - station.epoch_year;
    let x = station.x_m + station.vx_m_per_year * dt;
    let y = station.y_m + station.vy_m_per_year * dt;
    let z = station.z_m + station.vz_m_per_year * dt;
    let e2 = 2.0 * WGS84_F - WGS84_F * WGS84_F;
    let p = (x * x + y * y).sqrt();
    if !p.is_finite() || p <= 0.0 {
        return None;
    }
    let mut lat = z.atan2(p * (1.0 - e2));
    for _ in 0..6 {
        let sl = lat.sin();
        let radius = WGS84_A_M / (1.0 - e2 * sl * sl).sqrt();
        let height = p / lat.cos() - radius;
        lat = z.atan2(p * (1.0 - e2 * radius / (radius + height)));
    }
    let lon = y.atan2(x);
    let up_itrf = [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()];
    let rotated = rotate_body_vector_to_icrs(&station.body, up_itrf, tdb, ephemerides)?;
    let norm = (rotated[0] * rotated[0] + rotated[1] * rotated[1] + rotated[2] * rotated[2]).sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return None;
    }
    Some([rotated[0] / norm, rotated[1] / norm, rotated[2] / norm])
}

struct StationTrack {
    start: f64,
    step: f64,
    positions_km: Vec<[f64; 3]>,
    zenith: Vec<[f64; 3]>,
}

impl StationTrack {
    fn sample(values: &[[f64; 3]], start: f64, step: f64, t: f64) -> Option<[f64; 3]> {
        if values.is_empty() || !t.is_finite() || !step.is_finite() || step <= 0.0 {
            return None;
        }
        let x = (t - start) / step;
        if x < 0.0 || x > (values.len() - 1) as f64 + 1.0e-9 {
            return None;
        }
        let idx = (x.floor() as usize).min(values.len() - 1);
        if idx + 1 >= values.len() {
            return Some(values[idx]);
        }
        let s = x - idx as f64;
        if idx == 0 || idx + 2 >= values.len() {
            let a = values[idx];
            let b = values[idx + 1];
            return Some([
                a[0] + (b[0] - a[0]) * s,
                a[1] + (b[1] - a[1]) * s,
                a[2] + (b[2] - a[2]) * s,
            ]);
        }
        let p0 = values[idx - 1];
        let p1 = values[idx];
        let p2 = values[idx + 1];
        let p3 = values[idx + 2];
        let s2 = s * s;
        let s3 = s2 * s;
        let mut out = [0.0f64; 3];
        for axis in 0..3 {
            out[axis] = 0.5
                * (2.0 * p1[axis]
                    + (-p0[axis] + p2[axis]) * s
                    + (2.0 * p0[axis] - 5.0 * p1[axis] + 4.0 * p2[axis] - p3[axis]) * s2
                    + (-p0[axis] + 3.0 * p1[axis] - 3.0 * p2[axis] + p3[axis]) * s3);
        }
        Some(out)
    }

    fn position_at(&self, t: f64) -> Option<[f64; 3]> {
        Self::sample(&self.positions_km, self.start, self.step, t)
    }

    fn zenith_at(&self, t: f64) -> Option<[f64; 3]> {
        Self::sample(&self.zenith, self.start, self.step, t)
    }
}

fn build_station_tracks(
    stations: &HashMap<String, Station>,
    ephemerides: &HashMap<String, BodyEphemeris>,
    t_start: f64,
    t_end: f64,
    step: f64,
) -> HashMap<String, StationTrack> {
    let count = (((t_end - t_start) / step).ceil() as usize) + 1;
    let names: Vec<&String> = stations.keys().collect();
    std::thread::scope(|scope| {
        let handles: Vec<_> = names
            .into_iter()
            .map(|name| {
                let station = &stations[name.as_str()];
                scope.spawn(move || -> Option<(String, StationTrack)> {
                    let mut positions_km = Vec::with_capacity(count);
                    let mut zenith = Vec::with_capacity(count);
                    for index in 0..count {
                        let t = t_start + index as f64 * step;
                        let position = station_position(station, t, ephemerides)?;
                        positions_km.push([
                            position[0] / 1000.0,
                            position[1] / 1000.0,
                            position[2] / 1000.0,
                        ]);
                        zenith.push(station_zenith_icrs(station, t, ephemerides)?);
                    }
                    Some((
                        name.to_string(),
                        StationTrack {
                            start: t_start,
                            step,
                            positions_km,
                            zenith,
                        },
                    ))
                })
            })
            .collect();
        let mut out = HashMap::new();
        for handle in handles {
            if let Ok(Some((name, track))) = handle.join() {
                out.insert(name, track);
            }
        }
        out
    })
}

fn media_delays_for_observation(
    ctx: &FitContext<'_>,
    obs: &FitObs,
    tdb: f64,
    station_pos_km: [f64; 3],
    target_pos_km: [f64; 3],
) -> Option<(f64, f64)> {
    let station = ctx.stations.get(obs.station.as_ref())?;
    let unix = obs.time_unix + (tdb - obs.time_tdb);
    let complex = station_complex(obs.station.as_ref())?;
    let atc_dry = ctx.media.atc_value(complex, "DRY", unix);
    let atc_wet = ctx.media.atc_value(complex, "WET", unix);
    let (dry, wet) = match (atc_dry, atc_wet) {
        (Some(dry), Some(wet)) => (dry, wet),
        _ => {
            let series = ctx.tropo.as_ref()?;
            let terms = series.at(tdb);
            (terms.dry_m?, terms.wet_m?)
        }
    };
    let dry = dry + station.dry_offset_m?;
    if !dry.is_finite() || !wet.is_finite() {
        return None;
    }
    let zenith = ctx.tracks.get(obs.station.as_ref())?.zenith_at(tdb)?;
    let dir = [
        target_pos_km[0] - station_pos_km[0],
        target_pos_km[1] - station_pos_km[1],
        target_pos_km[2] - station_pos_km[2],
    ];
    let distance = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if !distance.is_finite() || distance <= 0.0 {
        return None;
    }
    let sin_el = (dir[0] * zenith[0] + dir[1] * zenith[1] + dir[2] * zenith[2]) / distance;
    if !sin_el.is_finite() || sin_el <= 0.0 {
        return None;
    }
    let tropo_one_way_m = (dry + wet) / sin_el;
    let iono_cal = ctx.media.iono_value(complex, "CHPART", unix)?;
    let (up_hz, down_hz) = obs.carrier_hz?;
    if !up_hz.is_finite() || up_hz <= 0.0 || !down_hz.is_finite() || down_hz <= 0.0 {
        return None;
    }
    let up_scale = (IONO_CALIBRATION_HZ / up_hz).powi(2);
    let down_scale = (IONO_CALIBRATION_HZ / down_hz).powi(2);
    let iono_two_way_m = iono_cal * (up_scale + down_scale);
    if !tropo_one_way_m.is_finite() || !iono_two_way_m.is_finite() {
        return None;
    }
    Some((tropo_one_way_m, iono_two_way_m))
}

struct FitDynamics<'a> {
    center_body: &'a str,
    ephemerides: &'a HashMap<String, BodyEphemeris>,
    bodies: &'a [(String, f64)],
    gravity: &'a gfc::GfcModel,
    srp: &'a AuxRows,
    albedo: &'a AuxRows,
    attitude: &'a AntennaModel,
    sun_name: &'a str,
    albedo_outside: std::sync::atomic::AtomicUsize,
    absence: std::cell::Cell<u8>,
}

impl FitDynamics<'_> {
    fn acceleration(&self, t: f64, r_m: [f64; 3]) -> Option<[f64; 3]> {
        let Some((bx, by, bz)) = icrs_to_body_fixed(
            r_m[0],
            r_m[1],
            r_m[2],
            t,
            self.center_body,
            self.ephemerides,
        ) else {
            self.absence.set(1);
            return None;
        };
        let radius = (bx * bx + by * by + bz * bz).sqrt();
        if !radius.is_finite() || radius <= 0.0 {
            self.absence.set(2);
            return None;
        }
        let colat = (bz / radius).clamp(-1.0, 1.0).acos().to_degrees();
        let lon = by.atan2(bx).to_degrees();
        let Some(a_body) = self.gravity.acceleration_analytic(radius, colat, lon) else {
            self.absence.set(3);
            return None;
        };
        let Some(a_rot) = rotate_body_vector_to_icrs(self.center_body, a_body, t, self.ephemerides)
        else {
            self.absence.set(4);
            return None;
        };
        let mut a = [a_rot[0], a_rot[1], a_rot[2]];
        for (name, gm) in self.bodies {
            if name == self.center_body {
                continue;
            }
            let Some(body_pos) = body_barycenter_position(name, t, self.ephemerides) else {
                self.absence.set(5);
                return None;
            };
            let dx = body_pos[0] - r_m[0];
            let dy = body_pos[1] - r_m[1];
            let dz = body_pos[2] - r_m[2];
            let d2 = dx * dx + dy * dy + dz * dz;
            if !d2.is_finite() || d2 <= 0.0 {
                self.absence.set(6);
                return None;
            }
            let d3 = d2 * d2.sqrt();
            a[0] += gm * dx / d3;
            a[1] += gm * dy / d3;
            a[2] += gm * dz / d3;
        }
        let mjd2000 = t / 86_400.0 + 0.5;
        let Some(srp) = self.srp.at::<3>(mjd2000) else {
            self.absence.set(7);
            return None;
        };
        let Some(sun_pos) = body_barycenter_position(self.sun_name, t, self.ephemerides) else {
            self.absence.set(8);
            return None;
        };
        let mut to_sun = [
            sun_pos[0] - r_m[0],
            sun_pos[1] - r_m[1],
            sun_pos[2] - r_m[2],
        ];
        let sun_dist =
            (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
        if !sun_dist.is_finite() || sun_dist <= 0.0 {
            self.absence.set(9);
            return None;
        }
        to_sun = [
            to_sun[0] / sun_dist,
            to_sun[1] / sun_dist,
            to_sun[2] / sun_dist,
        ];
        let Some(q) = self.attitude.quaternion_at(t) else {
            self.absence.set(10);
            return None;
        };
        let matrix = aem::body_to_reference(q);
        let body_y = [matrix[0][1], matrix[1][1], matrix[2][1]];
        let dot_y = body_y[0] * to_sun[0] + body_y[1] * to_sun[1] + body_y[2] * to_sun[2];
        let mut e2 = [
            body_y[0] - dot_y * to_sun[0],
            body_y[1] - dot_y * to_sun[1],
            body_y[2] - dot_y * to_sun[2],
        ];
        let e2_norm = (e2[0] * e2[0] + e2[1] * e2[1] + e2[2] * e2[2]).sqrt();
        if !e2_norm.is_finite() || e2_norm <= 0.0 {
            self.absence.set(11);
            return None;
        }
        e2 = [e2[0] / e2_norm, e2[1] / e2_norm, e2[2] / e2_norm];
        let e3 = [
            to_sun[1] * e2[2] - to_sun[2] * e2[1],
            to_sun[2] * e2[0] - to_sun[0] * e2[2],
            to_sun[0] * e2[1] - to_sun[1] * e2[0],
        ];
        for axis in 0..3 {
            a[axis] += 1000.0 * (srp[0] * to_sun[axis] + srp[1] * e2[axis] + srp[2] * e3[axis]);
        }
        match self.albedo.at::<3>(mjd2000) {
            Some(albedo) => {
                a[0] += 1000.0 * albedo[0];
                a[1] += 1000.0 * albedo[1];
                a[2] += 1000.0 * albedo[2];
            }
            None => {
                self.albedo_outside
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if a.iter().all(|value| value.is_finite()) {
            Some(a)
        } else {
            self.absence.set(12);
            None
        }
    }
}

fn deriv6(t: f64, state: [f64; 6], dynamics: &FitDynamics<'_>) -> Option<[f64; 6]> {
    let acc = dynamics.acceleration(t, [state[0], state[1], state[2]])?;
    Some([state[3], state[4], state[5], acc[0], acc[1], acc[2]])
}

fn rk4_state_step(
    state: [f64; 6],
    t: f64,
    dt: f64,
    dynamics: &FitDynamics<'_>,
) -> Option<[f64; 6]> {
    let k1 = deriv6(t, state, dynamics)?;
    let mut s2 = state;
    for i in 0..6 {
        s2[i] = state[i] + 0.5 * dt * k1[i];
    }
    let k2 = deriv6(t + 0.5 * dt, s2, dynamics)?;
    let mut s3 = state;
    for i in 0..6 {
        s3[i] = state[i] + 0.5 * dt * k2[i];
    }
    let k3 = deriv6(t + 0.5 * dt, s3, dynamics)?;
    let mut s4 = state;
    for i in 0..6 {
        s4[i] = state[i] + dt * k3[i];
    }
    let k4 = deriv6(t + dt, s4, dynamics)?;
    let mut out = [0.0f64; 6];
    for i in 0..6 {
        out[i] = state[i] + dt / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
    }
    if out.iter().all(|value| value.is_finite()) {
        Some(out)
    } else {
        None
    }
}

struct TrajGrid {
    times: Vec<f64>,
    states: Vec<[f64; 6]>,
}

impl TrajGrid {
    fn state_at(&self, t: f64) -> Option<([f64; 3], [f64; 3])> {
        if self.times.is_empty() || !t.is_finite() {
            return None;
        }
        let first = *self.times.first()?;
        let last = *self.times.last()?;
        if t < first || t > last {
            return None;
        }
        if t == first {
            let s = self.states.first()?;
            return Some(([s[0], s[1], s[2]], [s[3], s[4], s[5]]));
        }
        if t == last {
            let s = self.states.last()?;
            return Some(([s[0], s[1], s[2]], [s[3], s[4], s[5]]));
        }
        let right = self.times.partition_point(|tt| *tt < t);
        if right == 0 || right >= self.times.len() {
            return None;
        }
        let left = right - 1;
        let t0 = self.times[left];
        let t1 = self.times[right];
        let span = t1 - t0;
        if span <= 0.0 {
            return None;
        }
        let s = (t - t0) / span;
        let s2 = s * s;
        let s3 = s2 * s;
        let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
        let h10 = s3 - 2.0 * s2 + s;
        let h01 = -2.0 * s3 + 3.0 * s2;
        let h11 = s3 - s2;
        let dh00 = 6.0 * s2 - 6.0 * s;
        let dh10 = 3.0 * s2 - 4.0 * s + 1.0;
        let dh01 = -6.0 * s2 + 6.0 * s;
        let dh11 = 3.0 * s2 - 2.0 * s;
        let a = self.states[left];
        let b = self.states[right];
        let mut pos = [0.0f64; 3];
        let mut vel = [0.0f64; 3];
        for axis in 0..3 {
            pos[axis] =
                a[axis] * h00 + a[axis + 3] * span * h10 + b[axis] * h01 + b[axis + 3] * span * h11;
            vel[axis] = (a[axis] * dh00
                + a[axis + 3] * span * dh10
                + b[axis] * dh01
                + b[axis + 3] * span * dh11)
                / span;
        }
        Some((pos, vel))
    }
}

fn propagate_fit(
    state0: [f64; 6],
    t0: f64,
    t_end: f64,
    t_impulse: f64,
    dv_m_s: f64,
    impulse_dir: [f64; 3],
    step_s: f64,
    dynamics: &FitDynamics<'_>,
) -> Option<TrajGrid> {
    if !step_s.is_finite() || step_s <= 0.0 || !dv_m_s.is_finite() {
        return None;
    }
    let mut times = vec![t0];
    let mut states = vec![state0];
    let mut t = t0;
    let mut s = state0;
    let mut impulse_applied = t_impulse <= t0;
    if impulse_applied {
        s[3] += dv_m_s * impulse_dir[0];
        s[4] += dv_m_s * impulse_dir[1];
        s[5] += dv_m_s * impulse_dir[2];
        states[0] = s;
    }
    while t < t_end - 1.0e-9 {
        let near = if impulse_applied {
            (t - t_impulse).abs() < 3600.0
        } else {
            (t_impulse - t).abs() < 3600.0
        };
        let base = if near { step_s.min(10.0) } else { step_s };
        let mut next = t + base;
        if !impulse_applied && next >= t_impulse {
            next = t_impulse;
        }
        if next > t_end {
            next = t_end;
        }
        let h = next - t;
        if h <= 0.0 {
            break;
        }
        s = rk4_state_step(s, t, h, dynamics)?;
        t = next;
        if !impulse_applied && (t - t_impulse).abs() <= 1.0e-9 {
            s[3] += dv_m_s * impulse_dir[0];
            s[4] += dv_m_s * impulse_dir[1];
            s[5] += dv_m_s * impulse_dir[2];
            impulse_applied = true;
        }
        times.push(t);
        states.push(s);
    }
    Some(TrajGrid { times, states })
}

fn target_position_km(grid: &TrajGrid, tdb: f64, phase_offset_km: [f64; 3]) -> Option<[f64; 3]> {
    let (pos, _vel) = grid.state_at(tdb)?;
    Some([
        pos[0] / 1000.0 + phase_offset_km[0],
        pos[1] / 1000.0 + phase_offset_km[1],
        pos[2] / 1000.0 + phase_offset_km[2],
    ])
}

fn target_state_km(
    grid: &TrajGrid,
    tdb: f64,
    phase_offset_km: [f64; 3],
) -> Option<([f64; 3], [f64; 3])> {
    let (pos, vel) = grid.state_at(tdb)?;
    Some((
        [
            pos[0] / 1000.0 + phase_offset_km[0],
            pos[1] / 1000.0 + phase_offset_km[1],
            pos[2] / 1000.0 + phase_offset_km[2],
        ],
        [vel[0] / 1000.0, vel[1] / 1000.0, vel[2] / 1000.0],
    ))
}

struct EndpointSolution {
    t_tx_actual: f64,
    bounce_tdb: f64,
    u_sum: [f64; 3],
}

fn solve_doppler_endpoint(
    grid: &TrajGrid,
    obs: &FitObs,
    t_rx: f64,
    ctx: &FitContext<'_>,
) -> Option<EndpointSolution> {
    let track = ctx.tracks.get(obs.station.as_ref())?;
    let offset = obs.phase_offset_icrs_km;
    let station_at = |t: f64| track.position_at(t);
    let target_state = |t: f64| target_state_km(grid, t, offset);
    let light = tdm::observation_light_time_station(
        t_rx,
        tdm::TimetagRef::Receive,
        station_at,
        target_state,
    )?;
    let geom_two_way = light.receive_tdb - light.transmit_tdb;
    let target_pos = target_position_km(grid, light.bounce_tdb, offset)?;
    let station_rx = track.position_at(light.receive_tdb)?;
    let station_tx = track.position_at(light.transmit_tdb)?;
    let (tropo_one_way_m, iono_two_way_m) =
        media_delays_for_observation(ctx, obs, light.receive_tdb, station_rx, target_pos)?;
    let media_two_way_s = (2.0 * tropo_one_way_m + iono_two_way_m) / omegaflow::archivar::C_LIGHT;
    let t_tx_actual = t_rx - geom_two_way - media_two_way_s;
    let u_dn = [
        target_pos[0] - station_rx[0],
        target_pos[1] - station_rx[1],
        target_pos[2] - station_rx[2],
    ];
    let u_up = [
        target_pos[0] - station_tx[0],
        target_pos[1] - station_tx[1],
        target_pos[2] - station_tx[2],
    ];
    let dn = (u_dn[0] * u_dn[0] + u_dn[1] * u_dn[1] + u_dn[2] * u_dn[2]).sqrt();
    let up = (u_up[0] * u_up[0] + u_up[1] * u_up[1] + u_up[2] * u_up[2]).sqrt();
    if !dn.is_finite() || !up.is_finite() || dn <= 0.0 || up <= 0.0 {
        return None;
    }
    let u_sum = [
        u_dn[0] / dn + u_up[0] / up,
        u_dn[1] / dn + u_up[1] / up,
        u_dn[2] / dn + u_up[2] / up,
    ];
    if !t_tx_actual.is_finite() || u_sum.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some(EndpointSolution {
        t_tx_actual,
        bounce_tdb: light.bounce_tdb,
        u_sum,
    })
}

enum FitEval {
    Range {
        residual_m: f64,
        bounce_tdb: f64,
        grad_r: [f64; 3],
    },
    Doppler {
        residual_hz: f64,
        bounce_a: f64,
        bounce_b: f64,
        grad_a: [f64; 3],
        grad_b: [f64; 3],
    },
}

fn evaluate_fit_obs(grid: &TrajGrid, obs: &FitObs, ctx: &FitContext<'_>) -> Option<FitEval> {
    let track = ctx.tracks.get(obs.station.as_ref())?;
    let offset = obs.phase_offset_icrs_km;
    match obs.kind {
        FitKind::Range {
            raw,
            unit_seconds,
            modulus,
            correction_range,
            transponder_s,
            station_delay_s,
            reference,
        } => {
            let station_at = |t: f64| track.position_at(t);
            let target_state = |t: f64| target_state_km(grid, t, offset);
            let light = tdm::observation_light_time_station(
                obs.time_tdb,
                reference,
                station_at,
                target_state,
            )?;
            let geom_two_way_s = light.receive_tdb - light.transmit_tdb;
            let target_pos = target_position_km(grid, light.bounce_tdb, offset)?;
            let station_rx = track.position_at(light.receive_tdb)?;
            let station_tx = track.position_at(light.transmit_tdb)?;
            let (tropo_one_way_m, iono_two_way_m) =
                media_delays_for_observation(ctx, obs, light.receive_tdb, station_rx, target_pos)?;
            let media_two_way_s =
                (2.0 * tropo_one_way_m + iono_two_way_m) / omegaflow::archivar::C_LIGHT;
            let reading = tdm::unfold_range(
                raw,
                modulus,
                Some(unit_seconds),
                geom_two_way_s,
                transponder_s,
            )?;
            let observed = match correction_range {
                Some(value) => reading.unfolded_seconds + value,
                None => reading.unfolded_seconds,
            };
            let mut predicted = geom_two_way_s + transponder_s + media_two_way_s;
            if let Some(station_delay) = station_delay_s {
                predicted += station_delay;
            }
            let residual_m = (observed - predicted) * omegaflow::archivar::C_LIGHT / 2.0;
            let u_dn = [
                target_pos[0] - station_rx[0],
                target_pos[1] - station_rx[1],
                target_pos[2] - station_rx[2],
            ];
            let u_up = [
                target_pos[0] - station_tx[0],
                target_pos[1] - station_tx[1],
                target_pos[2] - station_tx[2],
            ];
            let dn = (u_dn[0] * u_dn[0] + u_dn[1] * u_dn[1] + u_dn[2] * u_dn[2]).sqrt();
            let up = (u_up[0] * u_up[0] + u_up[1] * u_up[1] + u_up[2] * u_up[2]).sqrt();
            if !dn.is_finite() || !up.is_finite() || dn <= 0.0 || up <= 0.0 {
                return None;
            }
            let grad_r = [
                0.5 * (u_dn[0] / dn + u_up[0] / up),
                0.5 * (u_dn[1] / dn + u_up[1] / up),
                0.5 * (u_dn[2] / dn + u_up[2] / up),
            ];
            if !residual_m.is_finite() || grad_r.iter().any(|v| !v.is_finite()) {
                return None;
            }
            Some(FitEval::Range {
                residual_m,
                bounce_tdb: light.bounce_tdb,
                grad_r,
            })
        }
        FitKind::Doppler {
            measured_hz,
            freq_offset,
            turn_num,
            turn_den,
            interval_s,
            ref_kind,
            tx_file,
        } => {
            let ratio = turn_num / turn_den;
            let (t_a, t_b) = match ref_kind {
                0 => (obs.time_tdb, obs.time_tdb + interval_s),
                1 => (
                    obs.time_tdb - 0.5 * interval_s,
                    obs.time_tdb + 0.5 * interval_s,
                ),
                2 => (obs.time_tdb - interval_s, obs.time_tdb),
                _ => return None,
            };
            let ea = solve_doppler_endpoint(grid, obs, t_a, ctx)?;
            let eb = solve_doppler_endpoint(grid, obs, t_b, ctx)?;
            let mid_tx = 0.5 * (ea.t_tx_actual + eb.t_tx_actual);
            let f_up = match tx_file {
                Some(index) => ctx.tx.get(index)?.at(mid_tx)?,
                None => freq_offset / ratio,
            };
            let dt_tx = eb.t_tx_actual - ea.t_tx_actual;
            let predicted_hz = f_up * ratio * dt_tx / interval_s;
            let observed_hz = freq_offset + measured_hz;
            let residual_hz = observed_hz - predicted_hz;
            let k = f_up * ratio / interval_s;
            let c = omegaflow::archivar::C_LIGHT;
            let grad_b = [
                -k * eb.u_sum[0] / c,
                -k * eb.u_sum[1] / c,
                -k * eb.u_sum[2] / c,
            ];
            let grad_a = [
                k * ea.u_sum[0] / c,
                k * ea.u_sum[1] / c,
                k * ea.u_sum[2] / c,
            ];
            if !residual_hz.is_finite()
                || grad_a.iter().any(|v| !v.is_finite())
                || grad_b.iter().any(|v| !v.is_finite())
            {
                return None;
            }
            Some(FitEval::Doppler {
                residual_hz,
                bounce_a: ea.bounce_tdb,
                bounce_b: eb.bounce_tdb,
                grad_a,
                grad_b,
            })
        }
    }
}

fn flush_output() {
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return f64::NAN;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        0.5 * (sorted[n / 2 - 1] + sorted[n / 2])
    }
}

fn residual_statistics(values: &mut [f64]) -> Option<(usize, f64, f64, f64, f64)> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let centre = median(values);
    if !centre.is_finite() {
        return None;
    }
    let min = values[0];
    let max = values[values.len() - 1];
    let mut deviations: Vec<f64> = values.iter().map(|v| (v - centre).abs()).collect();
    deviations.sort_by(|a, b| a.total_cmp(b));
    let mad = median(&deviations);
    if !min.is_finite() || !max.is_finite() || !mad.is_finite() {
        return None;
    }
    Some((values.len(), min, centre, max, mad))
}

fn robust_scale(values: &mut [f64]) -> Option<f64> {
    let (_, _, centre, _, mad) = residual_statistics(values)?;
    let scale = 1.4826 * mad;
    if scale.is_finite() && scale > 0.0 && centre.is_finite() {
        Some(scale)
    } else {
        None
    }
}

fn invert_matrix(matrix: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = matrix.len();
    if n == 0 || matrix.iter().any(|row| row.len() != n) {
        return None;
    }
    let mut a = vec![vec![0.0f64; 2 * n]; n];
    for i in 0..n {
        for j in 0..n {
            a[i][j] = matrix[i][j];
        }
        a[i][n + i] = 1.0;
    }
    for col in 0..n {
        let mut pivot = col;
        for row in col + 1..n {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        let magnitude = a[pivot][col].abs();
        if !magnitude.is_finite() || magnitude < 1.0e-18 {
            return None;
        }
        a.swap(col, pivot);
        let divisor = a[col][col];
        for j in 0..2 * n {
            a[col][j] /= divisor;
        }
        for row in 0..n {
            if row == col {
                continue;
            }
            let factor = a[row][col];
            if factor == 0.0 {
                continue;
            }
            for j in 0..2 * n {
                a[row][j] -= factor * a[col][j];
            }
        }
    }
    let mut out = vec![vec![0.0f64; n]; n];
    for i in 0..n {
        for j in 0..n {
            let value = a[i][n + j];
            if !value.is_finite() {
                return None;
            }
            out[i][j] = value;
        }
    }
    Some(out)
}

fn read_f64_at(buf: &[u8], offset: usize) -> Option<f64> {
    let bytes: [u8; 8] = buf.get(offset..offset + 8)?.try_into().ok()?;
    Some(f64::from_le_bytes(bytes))
}

fn read_u32_at(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_granule_span(
    file: &mut std::fs::File,
    data_start: u64,
    record_bytes: u64,
    index: u64,
) -> Option<(f64, f64)> {
    file.seek(SeekFrom::Start(data_start + index * record_bytes))
        .ok()?;
    let mut head = [0u8; 16];
    file.read_exact(&mut head).ok()?;
    let t0 = f64::from_le_bytes(head[0..8].try_into().ok()?);
    let dt = f64::from_le_bytes(head[8..16].try_into().ok()?);
    Some((t0, dt))
}

fn load_ephemeris_window(path: &Path, jd_min: f64, jd_max: f64) -> Option<BodyEphemeris> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 8];
    file.read_exact(&mut header).ok()?;
    if header[0] != 0xCF || header[1] != 0x86 || (header[2] != 0x01 && header[2] != 0x02) {
        return None;
    }
    let version = header[2];
    let section_count = read_u32_at(&header, 4)? as usize;
    let mut granules = Vec::new();
    let mut props = None;
    for _ in 0..section_count {
        let mut section = [0u8; 16];
        file.read_exact(&mut section).ok()?;
        let stype = read_u32_at(&section, 0)?;
        let gcount = read_u32_at(&section, 4)? as u64;
        let degree = read_u32_at(&section, 8)?;
        let data_start = file.stream_position().ok()?;
        match stype {
            0 => {
                let n = degree as usize + 1;
                let record_bytes = (2 + 3 * n) as u64 * 8;
                let low_jd = jd_min - 2.0;
                let high_jd = jd_max + 2.0;
                let mut lo = 0u64;
                let mut hi = gcount;
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let (t0, dt) = read_granule_span(&mut file, data_start, record_bytes, mid)?;
                    if t0 + dt < low_jd {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                let first = lo;
                let mut lo = first;
                let mut hi = gcount;
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let (t0, dt) = read_granule_span(&mut file, data_start, record_bytes, mid)?;
                    if t0 - dt <= high_jd {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                let last = lo;
                if first < last {
                    file.seek(SeekFrom::Start(data_start + first * record_bytes))
                        .ok()?;
                    let count = (last - first) as usize;
                    let mut buf = vec![0u8; count * record_bytes as usize];
                    file.read_exact(&mut buf).ok()?;
                    for k in 0..count {
                        let base = k * record_bytes as usize;
                        let t0_jd = read_f64_at(&buf, base)?;
                        let dt_jd = read_f64_at(&buf, base + 8)?;
                        let mut cx = [0.0f64; CHEBYSHEV_N];
                        let mut cy = [0.0f64; CHEBYSHEV_N];
                        let mut cz = [0.0f64; CHEBYSHEV_N];
                        for j in 0..n.min(CHEBYSHEV_N) {
                            cx[j] = read_f64_at(&buf, base + (2 + j) * 8)?;
                            cy[j] = read_f64_at(&buf, base + (2 + n + j) * 8)?;
                            cz[j] = read_f64_at(&buf, base + (2 + 2 * n + j) * 8)?;
                        }
                        granules.push(ChebyshevGranule {
                            t0_jd,
                            dt_jd,
                            cx,
                            cy,
                            cz,
                        });
                    }
                }
                file.seek(SeekFrom::Start(data_start + gcount * record_bytes))
                    .ok()?;
            }
            1 => {
                if gcount != 12 {
                    return None;
                }
                let len = if version == 0x02 { 104usize } else { 96usize };
                let mut buf = vec![0u8; len];
                file.read_exact(&mut buf).ok()?;
                let mut values = [0.0f64; 12];
                for (index, slot) in values.iter_mut().enumerate() {
                    *slot = read_f64_at(&buf, index * 8)?;
                }
                let mask = if version == 0x02 {
                    u16::from_le_bytes(buf[96..98].try_into().ok()?)
                } else {
                    0xFFFF
                };
                let slot = |value: f64, bit: usize| -> Option<f64> {
                    if version == 0x02 {
                        if mask & (1u16 << (bit as u32)) != 0 {
                            Some(value)
                        } else {
                            None
                        }
                    } else if value != 0.0 {
                        Some(value)
                    } else {
                        None
                    }
                };
                let radius_m = values[6];
                let radii_b = slot(values[7], 7);
                let radii_c = slot(values[8], 8);
                props = Some(BodyProperties {
                    alpha0_deg: values[0],
                    dalpha0_dt_deg_per_century: values[1],
                    delta0_deg: values[2],
                    ddelta0_dt_deg_per_century: values[3],
                    w0_deg: values[4],
                    dw_dt_deg_per_day: values[5],
                    radius_m,
                    flattening: match radii_c {
                        Some(c) if radius_m > 0.0 => Some((radius_m - c) / radius_m),
                        _ => None,
                    },
                    gm: slot(values[11], 11),
                    j2: slot(values[9], 9),
                    j4: slot(values[10], 10),
                    radii_b,
                    radii_c,
                    nutation: None,
                    omega_g: None,
                });
            }
            2 => {
                file.seek(SeekFrom::Start(data_start + 40)).ok()?;
            }
            3 => {
                file.seek(SeekFrom::Start(data_start + gcount * 80)).ok()?;
            }
            _ => {
                let record_bytes = (2 + 3 * (degree as u64 + 1)) * 8;
                file.seek(SeekFrom::Start(data_start + gcount * record_bytes))
                    .ok()?;
            }
        }
    }
    if granules.is_empty() {
        return None;
    }
    Some(BodyEphemeris {
        granules,
        rotation_matrices: Vec::new(),
        props,
        medium: None,
        orbit: None,
        granule_hint: Arc::new(AtomicUsize::new(0)),
    })
}

fn load_fit_dynamics_inputs<'a>(
    earth_path: &Path,
    planets_dir: &Path,
    ephemerides: &'a mut HashMap<String, BodyEphemeris>,
    jd_min: f64,
    jd_max: f64,
) -> Option<(String, String, Vec<(String, f64)>)> {
    let earth = load_ephemeris_window(earth_path, jd_min, jd_max)?;
    let center_body = body_of_ephemeris_asset(earth_path.to_str()?)?;
    ephemerides.insert(center_body.clone(), earth);
    let table = body_table();
    let known: HashSet<String> = table.values().map(|body| body.name.clone()).collect();
    let sun_token = table
        .iter()
        .find(|(id, _)| **id == 10)
        .map(|(_, body)| body.name.clone())?;
    let mut candidates: Vec<(String, usize, String, PathBuf)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(planets_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(stem) = file_name.strip_prefix("ephemeris_") else {
                continue;
            };
            let Some(stem) = stem.strip_suffix(".bin") else {
                continue;
            };
            let tokens: Vec<&str> = stem.split('_').collect();
            let Some(token) = tokens
                .iter()
                .find(|token| known.contains(**token))
                .map(|token| (*token).to_string())
            else {
                continue;
            };
            let rank = if stem == token { 0 } else { 1 + stem.len() };
            candidates.push((token, rank, stem.to_string(), path));
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut chosen: HashMap<String, (String, PathBuf)> = HashMap::new();
    for (token, _rank, stem, path) in candidates {
        chosen.entry(token).or_insert((stem, path));
    }
    let mut bodies = Vec::new();
    let mut sun_name = None;
    for (token, (name, path)) in chosen {
        if token == center_body {
            continue;
        }
        let Some(parsed) = load_ephemeris_window(&path, jd_min, jd_max) else {
            continue;
        };
        let gm = parsed
            .props
            .as_ref()
            .and_then(|props| props.gm)
            .filter(|value| value.is_finite() && *value > 0.0);
        let gm = match gm {
            Some(value) => value,
            None if token == sun_token => omegaflow::archivar::odp::SUN_MU,
            None => continue,
        };
        if token == sun_token {
            sun_name = Some(name.clone());
        }
        ephemerides.insert(name.clone(), parsed);
        bodies.push((name, gm));
    }
    let sun_name = sun_name?;
    Some((center_body, sun_name, bodies))
}

fn fit_rosetta(
    package: &Path,
    earth_path: Option<&Path>,
    stations_path: Option<&Path>,
    gravity_path: &Path,
    planets_dir: &Path,
    lga_f: Option<[f64; 3]>,
    lga_r: Option<[f64; 3]>,
    hga_override: Option<[f64; 3]>,
    trans_override: Option<f64>,
    trans_x: Option<f64>,
    trans_s: Option<f64>,
    step_s: f64,
) -> Option<()> {
    let earth_path = earth_path?;
    let stations_path = stations_path?;
    if gravity_path.as_os_str().is_empty() || !planets_dir.is_dir() {
        println!(
            "rosetta_od: fit pending — --gravity and --planets name the field and the third-body set"
        );
        return None;
    }
    let Some(lsk) = embedded_lsk() else {
        println!("rosetta_od: fit pending — the embedded leap-second table is absent");
        return None;
    };
    let Some(stations) = load_stations(stations_path) else {
        println!(
            "rosetta_od: fit pending — the station table is absent or malformed: {}",
            stations_path.display()
        );
        return None;
    };
    println!("rosetta_od: fit stations loaded: {}", stations.len());
    let gravity_bytes = match std::fs::read(gravity_path) {
        Ok(bytes) => bytes,
        Err(_) => {
            println!(
                "rosetta_od: fit pending — the gravity file is not readable: {}",
                gravity_path.display()
            );
            return None;
        }
    };
    let gravity = match gfc::GfcModel::from_bytes_truncated(&gravity_bytes, GRAVITY_FIT_DEGREE) {
        Some(model) => model,
        None => {
            println!(
                "rosetta_od: fit pending — the gravity file cannot be read to degree {GRAVITY_FIT_DEGREE}: {}",
                gravity_path.display()
            );
            return None;
        }
    };
    drop(gravity_bytes);
    let srp = match AuxRows::load(&package.join("AUXILIARY_data/srp.ascii")) {
        Some(rows) => rows,
        None => {
            println!("rosetta_od: fit pending — srp.ascii is absent or malformed");
            return None;
        }
    };
    let albedo = match AuxRows::load(&package.join("AUXILIARY_data/alb.ascii")) {
        Some(rows) => rows,
        None => {
            println!("rosetta_od: fit pending — alb.ascii is absent or malformed");
            return None;
        }
    };
    let antenna = match AntennaModel::load(package, &lsk, lga_f, lga_r, hga_override) {
        Some(model) => model,
        None => {
            println!(
                "rosetta_od: fit pending — ros.aem, hga.ascii, com.ascii or the antenna schedule is absent"
            );
            return None;
        }
    };
    let (tropo, atc, iono) = load_fit_media(package);
    let media = MediaCsp::from_rows(atc, iono);
    let (observations, tx_series, tally) = build_fit_observations(
        package,
        &lsk,
        &stations,
        &antenna,
        trans_override,
        trans_x,
        trans_s,
    );
    if observations.is_empty() {
        println!(
            "rosetta_od: fit pending — no observation carries time, station, media and phase centre"
        );
        return None;
    }
    let max_time = observations
        .iter()
        .map(|obs| obs.time_tdb)
        .fold(f64::NEG_INFINITY, f64::max);
    let t_end = max_time + 7200.0;
    let oem_text = match std::fs::read_to_string(package.join("ros.oem")) {
        Ok(text) => text,
        Err(_) => {
            println!("rosetta_od: fit pending — ros.oem is not readable");
            return None;
        }
    };
    let oem_segments = match oem::parse_oem(&oem_text) {
        Some(segments) => segments,
        None => {
            println!("rosetta_od: fit pending — ros.oem does not parse");
            return None;
        }
    };
    let center_name = match oem_segments.first() {
        Some(segment) => segment.center_name.clone(),
        None => {
            println!("rosetta_od: fit pending — ros.oem carries no segment");
            return None;
        }
    };
    let barycentric = center_name.to_ascii_uppercase().contains("BARYCENTER");
    let points = oem::positions_in_center(&oem_segments, &center_name);
    let first = match points.first() {
        Some(point) => point,
        None => {
            println!("rosetta_od: fit pending — ros.oem carries no point in center {center_name}");
            return None;
        }
    };
    let t0 = first.seconds;
    let jd_min = t0 / 86_400.0 + 2_451_545.0;
    let jd_max = t_end / 86_400.0 + 2_451_545.0;
    let mut ephemerides = HashMap::new();
    let Some((center_body, sun_name, bodies)) =
        load_fit_dynamics_inputs(earth_path, planets_dir, &mut ephemerides, jd_min, jd_max)
    else {
        println!(
            "rosetta_od: fit pending — the body ephemerides do not carry the central body, the sun and the third bodies"
        );
        return None;
    };
    println!(
        "rosetta_od: fit ephemerides loaded: center {center_body}, sun {sun_name}, bodies {}",
        bodies.len()
    );
    let dynamics = FitDynamics {
        center_body: &center_body,
        ephemerides: &ephemerides,
        bodies: &bodies,
        gravity: &gravity,
        srp: &srp,
        albedo: &albedo,
        attitude: &antenna,
        sun_name: &sun_name,
        albedo_outside: std::sync::atomic::AtomicUsize::new(0),
        absence: std::cell::Cell::new(0),
    };
    let state0 = if barycentric {
        [
            first.position_km[0] * 1000.0,
            first.position_km[1] * 1000.0,
            first.position_km[2] * 1000.0,
            first.velocity_km_s[0] * 1000.0,
            first.velocity_km_s[1] * 1000.0,
            first.velocity_km_s[2] * 1000.0,
        ]
    } else {
        let earth_pos = body_barycenter_position(&center_body, t0, &ephemerides)?;
        let earth_vel = body_barycenter_velocity(&center_body, t0, &ephemerides)?;
        [
            first.position_km[0] * 1000.0 + earth_pos[0],
            first.position_km[1] * 1000.0 + earth_pos[1],
            first.position_km[2] * 1000.0 + earth_pos[2],
            first.velocity_km_s[0] * 1000.0 + earth_vel[0],
            first.velocity_km_s[1] * 1000.0 + earth_vel[1],
            first.velocity_km_s[2] * 1000.0 + earth_vel[2],
        ]
    };
    let earth_center = center_body.to_ascii_uppercase();
    let earth_points = oem::positions_in_center(&oem_segments, &earth_center);
    let perigee_point = match earth_points
        .iter()
        .min_by(|a, b| norm3(a.position_km).total_cmp(&norm3(b.position_km)))
    {
        Some(point) => point,
        None => {
            println!("rosetta_od: fit pending — ros.oem carries no Earth-centred perigee segment");
            return None;
        }
    };
    let t_perigee = perigee_point.seconds;
    let v_norm = norm3(perigee_point.velocity_km_s);
    if !v_norm.is_finite() || v_norm <= 0.0 {
        println!("rosetta_od: fit pending — the perigee velocity is absent");
        return None;
    }
    let impulse_dir = [
        perigee_point.velocity_km_s[0] / v_norm,
        perigee_point.velocity_km_s[1] / v_norm,
        perigee_point.velocity_km_s[2] / v_norm,
    ];
    let tracks = build_station_tracks(&stations, &ephemerides, t0 - 3600.0, t_end + 3600.0, 60.0);
    if tracks.len() != stations.len() {
        println!(
            "rosetta_od: fit pending — station tracks cover {} of {} stations",
            tracks.len(),
            stations.len()
        );
        return None;
    }
    let ctx = FitContext {
        stations: &stations,
        tropo: &tropo,
        media: &media,
        tracks: &tracks,
        tx: &tx_series,
    };
    println!(
        "rosetta_od: fit oem epoch {t0:.3} s, perigee {t_perigee:.3} s, span {t0:.3}..{t_end:.3} s, step {step_s} s, observations {}",
        observations.len()
    );
    flush_output();
    let initial_grid = match propagate_fit(
        state0,
        t0,
        t_end,
        t_perigee,
        0.0,
        impulse_dir,
        step_s,
        &dynamics,
    ) {
        Some(grid) => grid,
        None => {
            println!(
                "rosetta_od: fit pending — the initial propagation returned no finite state (acceleration absence code {})",
                dynamics.absence.get()
            );
            return None;
        }
    };
    println!(
        "rosetta_od: fit initial propagation points {} over {:.3} h",
        initial_grid.times.len(),
        (t_end - t0) / 3600.0
    );
    flush_output();
    let mut range_residuals: Vec<f64> = Vec::with_capacity(observations.len() / 2);
    let mut doppler_residuals: Vec<f64> = Vec::with_capacity(observations.len() / 2);
    let mut initial_absent = 0usize;
    let mut initial_range_absent = 0usize;
    let mut initial_doppler_absent = 0usize;
    let mut used_range_stations: HashSet<String> = HashSet::new();
    let mut initial_processed = 0usize;
    for obs in &observations {
        initial_processed += 1;
        if initial_processed % 100_000 == 0 {
            println!(
                "rosetta_od: fit initial residuals processed {initial_processed}/{}",
                observations.len()
            );
            flush_output();
        }
        if obs.time_tdb < t0 {
            continue;
        }
        let Some(eval) = evaluate_fit_obs(&initial_grid, obs, &ctx) else {
            initial_absent += 1;
            match obs.kind {
                FitKind::Range { .. } => initial_range_absent += 1,
                FitKind::Doppler { .. } => initial_doppler_absent += 1,
            }
            continue;
        };
        match eval {
            FitEval::Range { residual_m, .. } => {
                used_range_stations.insert(obs.station.to_string());
                range_residuals.push(residual_m);
            }
            FitEval::Doppler { residual_hz, .. } => doppler_residuals.push(residual_hz),
        }
    }
    match residual_statistics(&mut range_residuals) {
        Some((count, min, med, max, mad)) => println!(
            "rosetta_od: fit initial range residuals: count {count} min {min:.6} m median {med:.6} m max {max:.6} m MAD {mad:.6} m"
        ),
        None => println!("rosetta_od: fit initial range residuals: count 0"),
    }
    match residual_statistics(&mut doppler_residuals) {
        Some((count, min, med, max, mad)) => println!(
            "rosetta_od: fit initial Doppler residuals: count {count} min {min:.6} Hz median {med:.6} Hz max {max:.6} Hz MAD {mad:.6} Hz"
        ),
        None => println!("rosetta_od: fit initial Doppler residuals: count 0"),
    }
    println!(
        "rosetta_od: fit initial model-absent {initial_absent} (range {initial_range_absent}, Doppler {initial_doppler_absent})"
    );
    flush_output();
    let Some(sigma_range_m) = robust_scale(&mut range_residuals) else {
        println!("rosetta_od: fit pending — the range residuals carry no robust scale");
        return None;
    };
    let Some(sigma_doppler_hz) = robust_scale(&mut doppler_residuals) else {
        println!("rosetta_od: fit pending — the Doppler residuals carry no robust scale");
        return None;
    };
    let mut bias_stations: Vec<String> = stations
        .keys()
        .filter(|name| used_range_stations.contains(*name))
        .cloned()
        .collect();
    bias_stations.sort();
    let bias_index: HashMap<String, usize> = bias_stations
        .iter()
        .enumerate()
        .map(|(index, name)| (name.clone(), index))
        .collect();
    println!(
        "rosetta_od: fit bias stations: {}",
        bias_stations.join(", ")
    );
    let nparams = 7 + bias_stations.len();
    if nparams > 32 {
        println!("rosetta_od: fit pending — {nparams} parameters exceed the fixed Jacobian width");
        return None;
    }
    let mut params = vec![0.0f64; nparams];
    for (index, value) in state0.iter().enumerate() {
        params[index] = *value;
    }
    println!(
        "rosetta_od: fit gravity {} degree {} gm {:.6} m³/s² radius {:.3} m · bodies {} · phase source: {} · tropo: {} · iono calibration {} Hz · station delay: {}",
        gravity.head.modelname,
        gravity.nmax,
        gravity.head.gm_m3_s2,
        gravity.head.radius_m,
        bodies.len(),
        ANTENNA_PHASE_SOURCE,
        TROPO_MAPPING_CONVENTION,
        IONO_CALIBRATION_HZ,
        STATION_DELAY_CONVENTION
    );
    println!(
        "rosetta_od: fit observations {} carried, {} used-build, {} time absent, {} station absent, {} meta absent, {} carrier absent, {} transponder absent, {} antenna absent, {} correction absent, {} station-delay absent",
        tally.total,
        observations.len(),
        tally.absent_time,
        tally.absent_station,
        tally.absent_meta,
        tally.absent_carrier,
        tally.absent_transponder,
        tally.absent_antenna,
        tally.absent_correction,
        tally.absent_station_delay
    );
    flush_output();
    let mut last_dv_variance_unit = 0.0f64;
    let mut last_chi2 = 0.0f64;
    let mut last_used = 0usize;
    let mut last_rms_range = 0.0f64;
    let mut last_rms_doppler = 0.0f64;
    let epsilons = [10.0, 10.0, 10.0, 1.0e-3, 1.0e-3, 1.0e-3, 1.0e-6];
    for iteration in 0..4 {
        let iterations = iteration + 1;
        let Some(grid) = propagate_fit(
            [
                params[0], params[1], params[2], params[3], params[4], params[5],
            ],
            t0,
            t_end,
            t_perigee,
            params[6],
            impulse_dir,
            step_s,
            &dynamics,
        ) else {
            println!(
                "rosetta_od: fit pending — propagation returned no finite state in iteration {iterations} (acceleration absence code {})",
                dynamics.absence.get()
            );
            return None;
        };
        let mut partials: Vec<TrajGrid> = Vec::with_capacity(7);
        for index in 0..7 {
            let mut perturbed = params.clone();
            perturbed[index] += epsilons[index];
            let Some(grid_p) = propagate_fit(
                [
                    perturbed[0],
                    perturbed[1],
                    perturbed[2],
                    perturbed[3],
                    perturbed[4],
                    perturbed[5],
                ],
                t0,
                t_end,
                t_perigee,
                perturbed[6],
                impulse_dir,
                step_s,
                &dynamics,
            ) else {
                println!(
                    "rosetta_od: fit pending — the partial propagation for parameter {index} returned no finite state in iteration {iterations} (acceleration absence code {})",
                    dynamics.absence.get()
                );
                return None;
            };
            if grid_p.times.len() != grid.times.len() {
                println!(
                    "rosetta_od: fit pending — the partial propagation for parameter {index} has a different step count in iteration {iterations}"
                );
                return None;
            }
            let mut diff_states: Vec<[f64; 6]> = Vec::with_capacity(grid.states.len());
            for (a, b) in grid_p.states.iter().zip(grid.states.iter()) {
                let mut d = [0.0f64; 6];
                for axis in 0..6 {
                    d[axis] = (a[axis] - b[axis]) / epsilons[index];
                }
                diff_states.push(d);
            }
            partials.push(TrajGrid {
                times: grid.times.clone(),
                states: diff_states,
            });
        }
        let mut ata = vec![vec![0.0f64; nparams]; nparams];
        let mut atb = vec![0.0f64; nparams];
        let mut chi2 = 0.0f64;
        let mut used = 0usize;
        let mut sum_range_sq = 0.0f64;
        let mut count_range = 0usize;
        let mut sum_doppler_sq = 0.0f64;
        let mut count_doppler = 0usize;
        let mut absent_eval = 0usize;
        let mut iteration_processed = 0usize;
        for obs in &observations {
            iteration_processed += 1;
            if iteration_processed % 100_000 == 0 {
                println!(
                    "rosetta_od: fit iteration {iterations} processed {iteration_processed}/{}",
                    observations.len()
                );
                flush_output();
            }
            if obs.time_tdb < t0 || obs.time_tdb > t_end {
                continue;
            }
            let Some(eval) = evaluate_fit_obs(&grid, obs, &ctx) else {
                absent_eval += 1;
                continue;
            };
            let (
                residual,
                weight,
                bounce_range,
                bounce_a,
                bounce_b,
                grad_r,
                grad_a,
                grad_b,
                is_range,
            ) = match eval {
                FitEval::Range {
                    residual_m,
                    bounce_tdb,
                    grad_r,
                } => {
                    let Some(index) = bias_index.get(obs.station.as_ref()) else {
                        absent_eval += 1;
                        continue;
                    };
                    let bias = params[7 + *index];
                    (
                        residual_m - bias,
                        1.0 / (sigma_range_m * sigma_range_m),
                        Some(bounce_tdb),
                        None,
                        None,
                        Some(grad_r),
                        None,
                        None,
                        true,
                    )
                }
                FitEval::Doppler {
                    residual_hz,
                    bounce_a,
                    bounce_b,
                    grad_a,
                    grad_b,
                } => (
                    residual_hz,
                    1.0 / (sigma_doppler_hz * sigma_doppler_hz),
                    None,
                    Some(bounce_a),
                    Some(bounce_b),
                    None,
                    Some(grad_a),
                    Some(grad_b),
                    false,
                ),
            };
            if !residual.is_finite() {
                absent_eval += 1;
                continue;
            }
            let mut jac = [0.0f64; 32];
            if is_range {
                let (Some(bounce), Some(grad)) = (bounce_range, grad_r) else {
                    absent_eval += 1;
                    continue;
                };
                let mut partial_absent = false;
                for index in 0..7 {
                    let Some((dpos, _dvel)) = partials[index].state_at(bounce) else {
                        partial_absent = true;
                        break;
                    };
                    jac[index] = grad[0] * dpos[0] + grad[1] * dpos[1] + grad[2] * dpos[2];
                }
                if partial_absent {
                    absent_eval += 1;
                    continue;
                }
                if let Some(index) = bias_index.get(obs.station.as_ref()) {
                    jac[7 + index] = 1.0;
                }
                sum_range_sq += residual * residual;
                count_range += 1;
            } else {
                let (Some(bounce_a), Some(bounce_b), Some(grad_a), Some(grad_b)) =
                    (bounce_a, bounce_b, grad_a, grad_b)
                else {
                    absent_eval += 1;
                    continue;
                };
                let mut partial_absent = false;
                for index in 0..7 {
                    let (Some((da, _)), Some((db, _))) = (
                        partials[index].state_at(bounce_a),
                        partials[index].state_at(bounce_b),
                    ) else {
                        partial_absent = true;
                        break;
                    };
                    jac[index] = grad_a[0] * da[0]
                        + grad_a[1] * da[1]
                        + grad_a[2] * da[2]
                        + grad_b[0] * db[0]
                        + grad_b[1] * db[1]
                        + grad_b[2] * db[2];
                }
                if partial_absent {
                    absent_eval += 1;
                    continue;
                }
                sum_doppler_sq += residual * residual;
                count_doppler += 1;
            }
            if jac[..nparams].iter().any(|value| !value.is_finite()) {
                absent_eval += 1;
                continue;
            }
            for i in 0..nparams {
                let ji = jac[i];
                if ji == 0.0 {
                    continue;
                }
                atb[i] += weight * ji * residual;
                for j in 0..nparams {
                    ata[i][j] += weight * ji * jac[j];
                }
            }
            chi2 += weight * residual * residual;
            used += 1;
        }
        if used <= nparams {
            println!(
                "rosetta_od: fit pending — {} finite observation(s), {} parameter(s), {} model-absent",
                used, nparams, absent_eval
            );
            return None;
        }
        let mut column_scales = vec![0.0f64; nparams];
        for index in 0..nparams {
            let diagonal = ata[index][index];
            if !diagonal.is_finite() || diagonal <= 0.0 {
                println!(
                    "rosetta_od: fit pending — normal-matrix diagonal {index} is {diagonal} in iteration {iterations}"
                );
                return None;
            }
            column_scales[index] = 1.0 / diagonal.sqrt();
        }
        let mut scaled_ata = vec![vec![0.0f64; nparams]; nparams];
        for i in 0..nparams {
            for j in 0..nparams {
                scaled_ata[i][j] = ata[i][j] * column_scales[i] * column_scales[j];
            }
        }
        let scaled_rhs: Vec<f64> = (0..nparams).map(|i| atb[i] * column_scales[i]).collect();
        let Some(scaled_inverse) = invert_matrix(&scaled_ata) else {
            println!(
                "rosetta_od: fit pending — the scaled normal matrix is singular in iteration {iterations}"
            );
            return None;
        };
        let dx: Vec<f64> = (0..nparams)
            .map(|i| {
                let step = (0..nparams)
                    .map(|j| scaled_inverse[i][j] * scaled_rhs[j])
                    .sum::<f64>();
                column_scales[i] * step
            })
            .collect();
        if dx.iter().any(|value| !value.is_finite()) {
            println!("rosetta_od: fit pending — the normal-equation step is not finite");
            return None;
        }
        let dv_variance_unit = column_scales[6] * column_scales[6] * scaled_inverse[6][6];
        for i in 0..nparams {
            params[i] += dx[i];
        }
        last_dv_variance_unit = dv_variance_unit;
        last_chi2 = chi2;
        last_used = used;
        last_rms_range = if count_range > 0 {
            (sum_range_sq / count_range as f64).sqrt()
        } else {
            f64::NAN
        };
        last_rms_doppler = if count_doppler > 0 {
            (sum_doppler_sq / count_doppler as f64).sqrt()
        } else {
            f64::NAN
        };
        let max_pos = dx[0].abs().max(dx[1].abs()).max(dx[2].abs());
        let max_vel = dx[3].abs().max(dx[4].abs()).max(dx[5].abs());
        let max_dv = dx[6].abs();
        println!(
            "rosetta_od: fit iteration {iterations} — used {used} (range {count_range}, Doppler {count_doppler}), model-absent {absent_eval}, steps |dr| {max_pos:.3} m · |dv0| {max_vel:.6e} m/s · |ddV| {max_dv:.6e} m/s · dV {:.6} mm/s",
            params[6] * 1000.0
        );
        flush_output();
        if max_pos < 0.05 && max_vel < 1.0e-5 && max_dv < 1.0e-8 {
            break;
        }
    }
    let dof = last_used as f64 - nparams as f64;
    if dof <= 0.0 {
        println!("rosetta_od: fit pending — no degree of freedom in the normal equations");
        return None;
    }
    let scale = last_chi2 / dof;
    let cov_dv = last_dv_variance_unit * scale;
    if !cov_dv.is_finite() || cov_dv < 0.0 {
        println!("rosetta_od: fit pending — the dV variance is not finite");
        return None;
    }
    let sigma_dv_mm_s = cov_dv.sqrt() * 1000.0;
    let dv_mm_s = params[6] * 1000.0;
    let mut pass_keys: HashSet<(String, i64)> = HashSet::new();
    for obs in &observations {
        if obs.time_tdb < t0 {
            continue;
        }
        if let Some(unix) = lsk.tdb_to_unix(obs.time_tdb) {
            pass_keys.insert((obs.station.to_string(), (unix / 86_400.0).floor() as i64));
        }
    }
    let passes = pass_keys.len();
    println!(
        "rosetta_od: fit residuals rms range {:.3} m · rms Doppler {:.3} Hz · robust sigma range {:.3} m · robust sigma Doppler {:.3} Hz · scale {:.3}",
        last_rms_range, last_rms_doppler, sigma_range_m, sigma_doppler_hz, scale
    );
    println!(
        "rosetta_od: fit albedo samples outside the flyby window omitted: {} force-evaluation(s)",
        dynamics
            .albedo_outside
            .load(std::sync::atomic::Ordering::Relaxed)
    );
    println!(
        "dV at perigee {:.3} +- {:.3} mm/s from {} passes",
        dv_mm_s, sigma_dv_mm_s, passes
    );
    flush_output();
    Some(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut package = PathBuf::from(".");
    let mut earth = PathBuf::new();
    let mut stations = PathBuf::new();
    let mut gravity = PathBuf::new();
    let mut planets_dir = PathBuf::from("sources/ssd.jpl.nasa.gov");
    let mut transponder: Option<f64> = None;
    let mut transponder_x: Option<f64> = None;
    let mut transponder_s: Option<f64> = None;
    let mut step_s: Option<f64> = None;
    let mut check = false;
    let mut fit: Option<String> = None;
    let mut media = false;
    let mut range = false;
    let mut forces = false;
    let mut propagation = false;
    let mut antenna = false;
    let mut lga_f: Option<[f64; 3]> = None;
    let mut lga_r: Option<[f64; 3]> = None;
    let mut hga_phase: Option<[f64; 3]> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--package" => {
                if let Some(value) = args.get(i + 1) {
                    package = PathBuf::from(value);
                }
                i += 2;
            }
            "--earth" => {
                if let Some(value) = args.get(i + 1) {
                    earth = PathBuf::from(value);
                }
                i += 2;
            }
            "--stations" => {
                if let Some(value) = args.get(i + 1) {
                    stations = PathBuf::from(value);
                }
                i += 2;
            }
            "--check-lighttime" => {
                check = true;
                i += 1;
            }
            "--fit" => {
                if let Some(value) = args.get(i + 1)
                    && !value.starts_with("--")
                {
                    fit = Some(value.clone());
                    i += 2;
                } else {
                    fit = Some("39-passes".to_string());
                    i += 1;
                }
            }
            "--check-media" => {
                media = true;
                i += 1;
            }
            "--check-antenna" => {
                antenna = true;
                i += 1;
            }
            "--lga-f" => {
                if let Some(value) = args.get(i + 1) {
                    lga_f = parse_vec3(value);
                }
                i += 2;
            }
            "--lga-r" => {
                if let Some(value) = args.get(i + 1) {
                    lga_r = parse_vec3(value);
                }
                i += 2;
            }
            "--hga-phase" => {
                if let Some(value) = args.get(i + 1) {
                    hga_phase = parse_vec3(value);
                }
                i += 2;
            }
            "--check-range" => {
                range = true;
                i += 1;
            }
            "--transponder-delay" => {
                if let Some(value) = args.get(i + 1) {
                    transponder = value.parse().ok();
                }
                i += 2;
            }
            "--transponder-delay-x" => {
                if let Some(value) = args.get(i + 1) {
                    transponder_x = value.parse().ok();
                }
                i += 2;
            }
            "--transponder-delay-s" => {
                if let Some(value) = args.get(i + 1) {
                    transponder_s = value.parse().ok();
                }
                i += 2;
            }
            "--step-s" => {
                if let Some(value) = args.get(i + 1) {
                    step_s = value.parse().ok();
                }
                i += 2;
            }
            "--gravity" => {
                if let Some(value) = args.get(i + 1) {
                    gravity = PathBuf::from(value);
                }
                i += 2;
            }
            "--check-forces" => {
                forces = true;
                i += 1;
            }
            "--check-propagation" => {
                propagation = true;
                i += 1;
            }
            "--planets" => {
                if let Some(value) = args.get(i + 1) {
                    planets_dir = PathBuf::from(value);
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    let earth_arg = if earth.as_os_str().is_empty() {
        None
    } else {
        Some(earth.as_path())
    };
    let stations_arg = if stations.as_os_str().is_empty() {
        None
    } else {
        Some(stations.as_path())
    };
    if let Some(spec) = fit {
        let passes = spec.trim_end_matches("-passes").trim();
        let mut absent = Vec::new();
        if earth_arg.is_none() {
            absent.push("--earth");
        }
        if stations_arg.is_none() {
            absent.push("--stations");
        }
        if gravity.as_os_str().is_empty() {
            absent.push("--gravity");
        }
        if !planets_dir.is_dir() {
            absent.push("--planets");
        }
        let tdm_count = tdm_files(&package).len();
        println!(
            "rosetta_od: fit {spec} target passes {passes} — {tdm_count} TDM file(s), {}",
            if absent.is_empty() {
                "inputs present".to_string()
            } else {
                format!("fit inputs absent: {}", absent.join(", "))
            }
        );
        if absent.is_empty() {
            let step = match step_s {
                Some(value) if value.is_finite() && value > 0.0 => value,
                _ => 60.0,
            };
            if fit_rosetta(
                &package,
                earth_arg,
                stations_arg,
                &gravity,
                &planets_dir,
                lga_f,
                lga_r,
                hga_phase,
                transponder,
                transponder_x,
                transponder_s,
                step,
            )
            .is_none()
            {
                println!(
                    "rosetta_od: fit pending — the observation model or the normal equations left the finite range"
                );
            }
        } else {
            println!(
                "pending: no observation model — fit inputs absent: {}",
                absent.join(", ")
            );
        }
        return;
    }
    if antenna {
        if check_antenna(&package, lga_f, lga_r, hga_phase).is_none() {
            println!(
                "rosetta_od: antenna absent — {} carries no readable Earth-centred OEM state",
                package.join("ros.oem").display()
            );
        }
        return;
    }
    if media {
        check_media(&package);
        return;
    }
    if range {
        if check_range(&package, earth_arg, stations_arg, transponder).is_none() {
            println!(
                "rosetta_od: range absent — --earth and --stations name the prior; without them the wrap count has no anchor"
            );
        }
        return;
    }
    if propagation {
        let Some(earth_path) = earth_arg else {
            println!("rosetta_od: propagation absent — --earth names the body ephemeris");
            return;
        };
        if check_propagation(&package, earth_path, &planets_dir).is_none() {
            println!(
                "rosetta_od: propagation absent — the OEM or the planet set carries no readable state"
            );
        }
        return;
    }
    if forces {
        let Some(earth_path) = earth_arg else {
            println!("rosetta_od: forces absent — --earth names the body ephemeris");
            return;
        };
        if gravity.as_os_str().is_empty() {
            println!("rosetta_od: forces absent — --gravity names the field");
            return;
        }
        if check_forces(&package, earth_path, &gravity).is_none() {
            println!(
                "rosetta_od: forces absent — {} or {} carry no readable state",
                package.join("ros.oem").display(),
                gravity.display()
            );
        }
        return;
    }
    if !check {
        println!(
            "rosetta_od: no mode named — the checks are `--check-lighttime`, `--check-media`, `--check-range`, `--check-forces`, `--check-propagation` and `--check-antenna`; the fit is not built"
        );
        return;
    }
    if check_lighttime(&package, earth_arg, stations_arg).is_none()
        && earth_arg.is_some()
        && stations_arg.is_some()
    {
        println!(
            "rosetta_od: lighttime absent — {} or {} carry no readable state",
            package.join("ros.oem").display(),
            package.display()
        );
    }
}
