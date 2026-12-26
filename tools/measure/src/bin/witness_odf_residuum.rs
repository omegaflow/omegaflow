use std::collections::{BTreeMap, HashMap};

use omegaflow::archivar::vmf3::{GridCell, Vmf3Product, grid_product, parse_grid_bin};
use omegaflow::archivar::{
    BodyEphemeris, C_LIGHT, body_barycenter_position, body_barycenter_velocity,
    body_fixed_to_icrs_smooth, parse_exact_ephemeris_named,
};
use omegaflow::kepler::GM_SUN_M3_S2;
use omegaflow::mathematikerin::receiver::{
    TwoWayDopplerInputs, two_way_doppler, two_way_light_time,
};
use omegaflow::mathematikerin::tropo::slant_delay_m;
use omegaflow::odf::{
    OdfAsset, load_odf_asset, odf_turn_ratio, parse_p11r_bin, ref_uplink_hz, write_p11r_bin,
};
use omegaflow::odp::{dsn_host, dsn_station};

const PROG: &str = "witness-resid";

const VMF3_GRID_PATH: &str = "sources/vmf.geo.tuwien.ac.at/vmf3_grid.bin";
const TROPO_RATE_DT_S: f64 = 30.0;

const TROPO_CONVENTION: &str = "the tropospheric range correction enters the modeled two-way range-rate: the VMF3 grid product (vmf3_bin, 1x1) is bilinearly interpolated at the receive station lat/lon and the observation mjd, the empirical b/c from the degree-12 SH model are added, and the one-way slant delay tau(el) = mf_h(el)*zhd + mf_w(el)*zwd is formed at the geometric elevation of the line of sight; the two-way range-rate correction is 2*d(tau)/dt, a symmetric-in-sign forward difference over TROPO_RATE_DT_S with the station held at the receive epoch (Earth rotation over 30 s is sub-metre for the delay derivative); the entry point is the line `let rate = ... + tropo_rate` in the model loop; pending (nicht_gemessen) grid asset, coefficients, or elevation at or below the horizon -> no tropospheric term (the geometric rate stands, 0 honored, named)";

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm3(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn elevation_rad(station_km: [f64; 3], target_km: [f64; 3]) -> Option<f64> {
    let los = sub3(target_km, station_km);
    let n_los = norm3(los);
    let n_up = norm3(station_km);
    if !(n_los > 0.0 && n_up > 0.0) {
        return None;
    }
    let sin_el = (dot3(los, station_km) / (n_los * n_up)).clamp(-1.0, 1.0);
    let el = sin_el.asin();
    if el.is_finite() { Some(el) } else { None }
}

fn tropo_slant_m(product: &Vmf3Product, station_km: [f64; 3], target_km: [f64; 3]) -> Option<f64> {
    let el = elevation_rad(station_km, target_km)?;
    slant_delay_m(el, product.zhd_m, product.zwd_m, product.coefficients)
}

#[derive(Clone, Copy)]
struct Witness {
    body: &'static str,
    asset: OdfAsset,
    residuum_path: &'static str,
    tag: &'static str,
}

const WITNESSES: [Witness; 2] = [
    Witness {
        body: "pioneer10_daily",
        asset: OdfAsset::Pioneer10,
        residuum_path: "sources/spdf.gsfc.nasa.gov/pioneer10_residuum.bin",
        tag: "w10-resid",
    },
    Witness {
        body: "galileo_e1",
        asset: OdfAsset::Galileo,
        residuum_path: "sources/pds-ppi.igpp.ucla.edu/galileo_residuum.bin",
        tag: "gal-resid",
    },
];

fn witness_source(body: &str) -> Option<Witness> {
    WITNESSES.iter().find(|w| w.body == body).copied()
}

fn known_bodies() -> String {
    WITNESSES
        .iter()
        .map(|w| w.body)
        .collect::<Vec<_>>()
        .join(", ")
}

const GAP_PASS_S: f64 = 5.0 * 86400.0;
const GAP_BLOCK_S: f64 = 120.0;
const MIN_BLOCK: usize = 4;
const F_ALIAS: f64 = 0.714e-3;
const LS_FLO: f64 = 0.0004;
const LS_FHI: f64 = 0.0015;
const LS_STEP: f64 = 0.00002;
const FLOOR_FLO: f64 = 0.0008;
const FLOOR_FHI: f64 = 0.0012;
const MIN_CELL: usize = 500;

const BEAT_BOUND: f64 = 5.0e5;

const METRES_PER_KM: f64 = 1000.0;

const ODF_DOPPLER_CONVENTION: &str = "the ODF observable is a residual frequency in Hz; the receiver chain returns an absolute downlink observable_hz, so the comparable modeled residual is observable_hz - f_ref_hz * turn_ratio; the per-pass fit consumes the equivalent two-way range-rate (nominal_hz - observable_hz) * C_LIGHT / nominal_hz with nominal_hz = f_ref_hz * turn_ratio (positive receding, m/s), which is the retired downlink_rate_core + uplink_rate sum; f_ref_hz = ref_uplink_hz(data_type, odf_ref_hz); turn_ratio follows the (uplink, downlink) band pair per JPL 810-005 module 201 Rev F Table 1 (S/S 240/221, S/X 880/221, X/S 240/749, X/X 880/749); the uplink band id travels with each raw ODF orbit record (pending (nicht_gemessen) -> no model, 0 honored) — the downlink band alone does not determine the ratio (channel 28: S- or X-uplink with a coherent X-downlink); a one-way observation (data_type 11) uses the chain's downlink_hz leg; station and target ICRS vectors are metres and are scaled into km for the receiver chain; the gravitator worldline is declared per act (--gravitator <body>, loaded from ephemeris_<body>.bin) at the bounce epoch; the Shapiro GM is GM_SUN_M3_S2";

fn jd_date(tdb: f64) -> String {
    let jd = tdb / 86400.0 + 2451545.0;
    let unix_day = (jd - 2440587.5).round() as i64;
    match omegaflow::spectral::civil_from_days(unix_day) {
        Some((y, m, d)) => format!("{y:04}-{m:02}-{d:02}"),
        None => format!("tdb {tdb:.0} s"),
    }
}

fn fixed_effects_1(
    x: &[f64],
    obs: &[f64],
    times: &[f64],
) -> Option<(f64, Vec<f64>, Vec<usize>, Vec<f64>)> {
    let n = x.len();
    let mut epoch = vec![0usize; n];
    let mut eid = 0usize;
    for i in 0..n {
        if i > 0 && times[i] - times[i - 1] > GAP_PASS_S {
            eid += 1;
        }
        epoch[i] = eid;
    }
    let n_epoch = eid + 1;
    let mut mx = vec![0.0f64; n_epoch];
    let mut mo = vec![0.0f64; n_epoch];
    let mut cnt = vec![0usize; n_epoch];
    for i in 0..n {
        let e = epoch[i];
        mx[e] += x[i];
        mo[e] += obs[i];
        cnt[e] += 1;
    }
    for e in 0..n_epoch {
        mx[e] /= cnt[e] as f64;
        mo[e] /= cnt[e] as f64;
    }
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for i in 0..n {
        let dx = x[i] - mx[epoch[i]];
        let dy = obs[i] - mo[epoch[i]];
        sxx += dx * dx;
        sxy += dx * dy;
    }
    if sxx.abs() < 1e-300 {
        return None;
    }
    let a = sxy / sxx;
    let mut offset = vec![0.0f64; n_epoch];
    for e in 0..n_epoch {
        offset[e] = mo[e] - a * mx[e];
    }
    let mut resid = vec![0.0f64; n];
    for i in 0..n {
        resid[i] = obs[i] - a * x[i] - offset[epoch[i]];
    }
    Some((a, resid, epoch, offset))
}

fn detrend_blocks(ts: &[f64], vs: &[f64], gap: f64, min_len: usize) -> (Vec<f64>, Vec<f64>) {
    let mut dts: Vec<f64> = Vec::new();
    let mut dvs: Vec<f64> = Vec::new();
    let mut lo = 0usize;
    while lo < ts.len() {
        let mut hi = lo + 1;
        while hi < ts.len() && ts[hi] - ts[hi - 1] <= gap {
            hi += 1;
        }
        if hi - lo >= min_len {
            let xt: Vec<f64> = ts[lo..hi].to_vec();
            let yv: Vec<f64> = vs[lo..hi].to_vec();
            let mx = xt.iter().sum::<f64>() / xt.len() as f64;
            let my = yv.iter().sum::<f64>() / yv.len() as f64;
            let mut num = 0.0;
            let mut den = 0.0;
            for k in 0..xt.len() {
                num += (xt[k] - mx) * (yv[k] - my);
                den += (xt[k] - mx) * (xt[k] - mx);
            }
            let slope = if den.abs() > 1e-300 { num / den } else { 0.0 };
            for k in 0..xt.len() {
                dts.push(xt[k]);
                dvs.push(yv[k] - (slope * (xt[k] - mx) + my));
            }
        }
        lo = hi;
    }
    (dts, dvs)
}

fn ls_peak(ts: &[f64], vs: &[f64], flo: f64, fhi: f64, step: f64) -> (f64, f64) {
    let m = ts.len() as f64;
    let vsum = vs.iter().sum::<f64>() / m;
    let mut best = (f64::NAN, 0.0);
    let mut f = flo;
    while f <= fhi {
        let mut s = 0.0;
        let mut c = 0.0;
        for &t in ts {
            let ph = std::f64::consts::TAU * f * t;
            s += ph.sin();
            c += ph.cos();
        }
        s /= m;
        c /= m;
        let mut ss = 0.0;
        let mut cc = 0.0;
        let mut sc = 0.0;
        let mut sy = 0.0;
        let mut cy = 0.0;
        for (i, &t) in ts.iter().enumerate() {
            let ph = std::f64::consts::TAU * f * t;
            let ds = ph.sin() - s;
            let dc = ph.cos() - c;
            let dv = vs[i] - vsum;
            ss += ds * ds;
            cc += dc * dc;
            sc += ds * dc;
            sy += ds * dv;
            cy += dc * dv;
        }
        let det = ss * cc - sc * sc;
        if det.abs() > 1e-300 {
            let a = (sy * cc - cy * sc) / det;
            let b = (cy * ss - sy * sc) / det;
            let p = (a * a + b * b) * m / 2.0;
            if p > best.1 {
                best = (f, p);
            }
        }
        f += step;
    }
    best
}

fn run_stats(ts: &[f64], gap: f64, min_len: usize) -> (usize, usize, usize) {
    let mut runs = 0usize;
    let mut max_len = 0usize;
    let mut covered = 0usize;
    let mut lo = 0usize;
    while lo < ts.len() {
        let mut hi = lo + 1;
        while hi < ts.len() && ts[hi] - ts[hi - 1] <= gap {
            hi += 1;
        }
        let len = hi - lo;
        if len >= min_len {
            runs += 1;
            covered += len;
            if len > max_len {
                max_len = len;
            }
        }
        lo = hi;
    }
    (runs, max_len, covered)
}

fn band_scan(tag: &str, label: &str, ts: &[f64], vs: &[f64], gap: f64) {
    let mut fts: Vec<f64> = Vec::new();
    let mut fvs: Vec<f64> = Vec::new();
    let mut n_beat = 0usize;
    for (i, &t) in ts.iter().enumerate() {
        if vs[i].is_finite() && vs[i].abs() <= BEAT_BOUND {
            fts.push(t);
            fvs.push(vs[i]);
        } else {
            n_beat += 1;
        }
    }
    let (dts, dvs) = detrend_blocks(&fts, &fvs, gap, MIN_BLOCK);
    if dts.len() < MIN_CELL {
        eprintln!(
            "{tag} {label}: {dts} detrended samples ({n_beat} beyond the beat bound discarded) — too short (0 honored)",
            dts = dts.len()
        );
        return;
    }
    let (fp, pp) = ls_peak(&dts, &dvs, LS_FLO, LS_FHI, LS_STEP);
    let (_, p_alias) = ls_peak(&dts, &dvs, F_ALIAS, F_ALIAS, 1e-12);
    let mut floor: Vec<f64> = Vec::new();
    let mut f = FLOOR_FLO;
    while f <= FLOOR_FHI {
        let (_, p) = ls_peak(&dts, &dvs, f, f, 1e-12);
        floor.push(p);
        f += LS_STEP;
    }
    floor.sort_by(f64::total_cmp);
    let fmed = floor[floor.len() / 2];
    let shape = [0.0004, 0.0006, F_ALIAS, 0.0008, 0.0010, 0.0012];
    let shape_line: Vec<String> = shape
        .iter()
        .map(|&sf| {
            let (_, p) = ls_peak(&dts, &dvs, sf, sf, 1e-12);
            format!("{:.1}×", p / fmed)
        })
        .collect();
    eprintln!(
        "{tag} {label}: n={}, peak {:.5} Hz ({:.1}× local floor [0,8–1,2 mHz]), A = {:.2e} Hz; at the 0,714 mHz alias: {:.1}× local floor ({n_beat} beyond the beat bound); form P(0,4/0,6/0,714/0,8/1,0/1,2 mHz) = {}",
        dts.len(),
        fp,
        pp / fmed,
        (2.0 * pp / dts.len() as f64).sqrt(),
        p_alias / fmed,
        shape_line.join("/")
    );
}

fn main() {
    let mut body: Option<String> = None;
    let mut gravitator: Option<String> = None;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        if arg == "--body" {
            body = it.next();
        } else if arg == "--gravitator" {
            gravitator = it.next();
        }
    }
    let Some(name) = body else {
        eprintln!(
            "{}: --body <name> required; known bodies: {}",
            PROG,
            known_bodies()
        );
        std::process::exit(2);
    };
    let Some(witness) = witness_source(&name) else {
        eprintln!(
            "{}: unknown body {name}; known bodies: {}",
            PROG,
            known_bodies()
        );
        std::process::exit(2);
    };
    let Some(gravitator) = gravitator else {
        eprintln!(
            "{PROG}: --gravitator <name> required; the gravitating worldline is declared per act"
        );
        std::process::exit(2);
    };
    run(witness, &gravitator);
}

fn run(witness: Witness, gravitator: &str) {
    let tag = witness.tag;
    let sc_body = witness.body;
    let Some(host) = dsn_host() else {
        eprintln!("{tag}: dsn host declaration void");
        return;
    };
    eprintln!("{tag} convention: {ODF_DOPPLER_CONVENTION}");
    eprintln!("{tag} tropo: {TROPO_CONVENTION}");
    let grid_cells: Option<Vec<GridCell>> = std::fs::read(VMF3_GRID_PATH)
        .ok()
        .and_then(|d| parse_grid_bin(&d));
    match &grid_cells {
        Some(cells) => eprintln!("{tag} tropo grid: {VMF3_GRID_PATH} ({} cells)", cells.len()),
        None => eprintln!(
            "{tag} tropo grid: {VMF3_GRID_PATH} pending (nicht_gemessen) or unparsed — the troposphere stays pending (nicht_gemessen) (named, 0 honored)"
        ),
    }
    let loaded = match load_odf_asset(witness.asset) {
        Ok(loaded) => loaded,
        Err(reason) => {
            eprintln!("{tag} raw ODF void ({reason})");
            return;
        }
    };
    for name in &loaded.missing {
        eprintln!("{tag} raw ODF source absent: {name}");
    }
    eprintln!(
        "{tag} raw ODF: {} sources, {} parsed, {} kept ({} skipped)",
        loaded.census.sources, loaded.census.parsed, loaded.census.kept, loaded.census.skipped
    );
    let records = loaded.rows;
    let bands = loaded.uplink_bands;
    let mut eph: HashMap<String, BodyEphemeris> = HashMap::new();
    for body in [host, sc_body, gravitator] {
        let p = format!("sources/ssd.jpl.nasa.gov/ephemeris_{body}.slice");
        match std::fs::read(&p)
            .ok()
            .and_then(|d| parse_exact_ephemeris_named(&d, body))
        {
            Some(e) => {
                eph.insert(body.to_string(), e);
            }
            None => {
                eprintln!("{tag} {body}: ephemeris bin void ({p})");
                return;
            }
        }
    }
    let sc = |t: f64| -> Option<([f64; 3], [f64; 3])> {
        Some((
            body_barycenter_position(sc_body, t, &eph)?,
            body_barycenter_velocity(sc_body, t, &eph)?,
        ))
    };
    let sc_km = |t: f64| -> Option<([f64; 3], [f64; 3])> {
        let (p, v) = sc(t)?;
        Some((
            [
                p[0] / METRES_PER_KM,
                p[1] / METRES_PER_KM,
                p[2] / METRES_PER_KM,
            ],
            [
                v[0] / METRES_PER_KM,
                v[1] / METRES_PER_KM,
                v[2] / METRES_PER_KM,
            ],
        ))
    };

    let mut cells: BTreeMap<(i64, i64, i64), (usize, f64, f64)> = BTreeMap::new();
    let mut station_span: BTreeMap<i64, (f64, f64, usize)> = BTreeMap::new();
    for r in &records {
        if r[8] < 2.0 {
            continue;
        }
        let key = (r[3] as i64, r[4] as i64, r[5] as i64);
        let e = cells
            .entry(key)
            .or_insert((0, f64::INFINITY, f64::NEG_INFINITY));
        e.0 += 1;
        if r[0] < e.1 {
            e.1 = r[0];
        }
        if r[0] > e.2 {
            e.2 = r[0];
        }
        let s = station_span
            .entry(r[3] as i64)
            .or_insert((f64::INFINITY, f64::NEG_INFINITY, 0));
        if r[0] < s.0 {
            s.0 = r[0];
        }
        if r[0] > s.1 {
            s.1 = r[0];
        }
        s.2 += 1;
    }
    eprintln!(
        "{tag} census: {} samples; stations (receive): {}",
        records.len(),
        station_span
            .iter()
            .map(|(st, (t0, t1, n))| format!("{st} n={n} {}..{}", jd_date(*t0), jd_date(*t1)))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    for ((rx, tx, mode), (n, _, _)) in &cells {
        let mname = match mode {
            11 => "one-way",
            12 => "two-way",
            13 => "three-way",
            14 => "three-way-coh",
            _ => "other",
        };
        if *n >= MIN_CELL || *mode == 13 || *mode == 14 {
            eprintln!("{tag}   {rx}×{tx} mode {mode} ({mname}): {n} samples");
        }
    }

    let mut modeled: Vec<[f64; 9]> = Vec::new();
    let mut resid_slot: Vec<Option<f64>> = Vec::new();
    let mut rdown_of: Vec<f64> = Vec::new();
    let mut no_station = 0usize;
    let mut no_model = 0usize;
    let mut no_comp = 0usize;
    let mut tropo_used = 0usize;
    let mut tropo_held = 0usize;
    for (r, uplink) in records.iter().zip(bands.iter()) {
        if r[8] < 2.0 {
            no_comp += 1;
            continue;
        }
        let mode = r[5] as i64;
        if !(11..=14).contains(&mode) {
            continue;
        }
        let rx = r[3] as i64;
        let tx = r[4] as i64;
        let Some((rx_lat, rx_lon, rx_alt)) = dsn_station(rx) else {
            no_station += 1;
            continue;
        };
        let need_tx = mode >= 12;
        let tx_ll = if need_tx {
            match dsn_station(tx) {
                Some(v) => Some(v),
                None => {
                    no_station += 1;
                    continue;
                }
            }
        } else {
            None
        };
        let t3 = r[0];
        let Some(uplink_band) = uplink else {
            no_model += 1;
            continue;
        };
        let Some(turn_ratio) = odf_turn_ratio(*uplink_band, r[6] as i64) else {
            no_model += 1;
            continue;
        };
        let f_ref_hz = ref_uplink_hz(mode as i32, r[2]);
        if !(f_ref_hz.is_finite() && f_ref_hz > 0.0) {
            no_model += 1;
            continue;
        }
        let Some(r_rx_m) = body_fixed_to_icrs_smooth(host, rx_lat, rx_lon, rx_alt, t3, &eph) else {
            no_model += 1;
            continue;
        };
        let r_rx = [
            r_rx_m[0] / METRES_PER_KM,
            r_rx_m[1] / METRES_PER_KM,
            r_rx_m[2] / METRES_PER_KM,
        ];
        let mut t_tx = t3;
        let mut r_tx = r_rx;
        let mut light = None;
        for _ in 0..8 {
            if let Some((tx_lat, tx_lon, tx_alt)) = tx_ll {
                let Some(p) = body_fixed_to_icrs_smooth(host, tx_lat, tx_lon, tx_alt, t_tx, &eph)
                else {
                    break;
                };
                r_tx = [
                    p[0] / METRES_PER_KM,
                    p[1] / METRES_PER_KM,
                    p[2] / METRES_PER_KM,
                ];
            }
            let Some(l) = two_way_light_time(t3, r_rx, r_tx, sc_km) else {
                break;
            };
            let settled = (l.t_tx_tdb - t_tx).abs() < 1e-9;
            t_tx = l.t_tx_tdb;
            light = Some(l);
            if settled {
                break;
            }
        }
        let Some(light) = light else {
            no_model += 1;
            continue;
        };
        let Some(sun_m) = body_barycenter_position(gravitator, light.t_bounce_tdb, &eph) else {
            no_model += 1;
            continue;
        };
        let sun_km = [
            sun_m[0] / METRES_PER_KM,
            sun_m[1] / METRES_PER_KM,
            sun_m[2] / METRES_PER_KM,
        ];
        let inputs = TwoWayDopplerInputs {
            t_rx_tdb: t3,
            station_rx_icrs_km: r_rx,
            station_tx_icrs_km: r_tx,
            f_ref_hz,
            turn_ratio,
            gravitator_icrs_km: Some(sun_km),
            gm_gravitator_m3_s2: Some(GM_SUN_M3_S2),
        };
        let Some(dop) = two_way_doppler(inputs, sc_km) else {
            no_model += 1;
            continue;
        };
        let nominal_hz = f_ref_hz * turn_ratio;
        let modeled_abs_hz = if mode == 11 {
            dop.downlink_hz
        } else {
            dop.observable_hz
        };
        let rate = (nominal_hz - modeled_abs_hz) * C_LIGHT / nominal_hz;
        let tropo_rate_m_s = match &grid_cells {
            Some(cells) => {
                let mjd = t3 / 86400.0 + 51544.5;
                grid_product(cells, mjd, rx_lat, rx_lon).and_then(|p| {
                    let tau0 = tropo_slant_m(&p, r_rx, light.bounce_pos_icrs_km)?;
                    let (p1, _v1) = sc_km(t3 + TROPO_RATE_DT_S)?;
                    let tau1 = tropo_slant_m(&p, r_rx, p1)?;
                    let d = 2.0 * (tau1 - tau0) / TROPO_RATE_DT_S;
                    if d.is_finite() { Some(d) } else { None }
                })
            }
            None => None,
        };
        if grid_cells.is_some() {
            if tropo_rate_m_s.is_some() {
                tropo_used += 1;
            } else {
                tropo_held += 1;
            }
        }
        let rate = match tropo_rate_m_s {
            Some(t) => rate + t,
            None => rate,
        };
        let rdown = (nominal_hz - dop.downlink_hz) * C_LIGHT / nominal_hz;
        if !rate.is_finite() || !rdown.is_finite() {
            no_model += 1;
            continue;
        }
        modeled.push([
            t3,
            f64::NAN,
            r[1],
            r[2],
            rate,
            rx as f64,
            tx as f64,
            mode as f64,
            r[8],
        ]);
        resid_slot.push(None);
        rdown_of.push(rdown);
    }
    eprintln!(
        "{tag} tropo: {tropo_used} samples carry a two-way tropospheric range-rate correction, {tropo_held} held without one (coefficients or elevation pending (nicht_gemessen) — named)"
    );
    eprintln!(
        "{tag} model: {} samples modeled ({} without station coordinates, {} without model, {} without compression) — skipped ones stay unwritten (0 honored)",
        modeled.len(),
        no_station,
        no_model,
        no_comp
    );
    if modeled.len() < 100 {
        eprintln!("{tag} too short — the series stays unwritten (0 honored)");
        return;
    }

    let rx_of: Vec<i64> = modeled.iter().map(|m| m[5] as i64).collect();
    let mut stations: Vec<i64> = rx_of.clone();
    stations.sort_unstable();
    stations.dedup();
    for st in &stations {
        let mut rates: Vec<f64> = Vec::new();
        let mut refs: Vec<f64> = Vec::new();
        let mut obs: Vec<f64> = Vec::new();
        let mut times: Vec<f64> = Vec::new();
        let mut idx: Vec<usize> = Vec::new();
        for (i, m) in modeled.iter().enumerate() {
            if m[5] as i64 == *st {
                rates.push(m[4]);
                refs.push(ref_uplink_hz(m[7] as i32, m[3]));
                obs.push(m[2]);
                times.push(m[0]);
                idx.push(i);
            }
        }
        let Some((a_full, resid, _, _)) = fixed_effects_1(&rates, &obs, &times) else {
            eprintln!("{tag} station {st}: basis fit void");
            continue;
        };
        let rms_full = (resid.iter().map(|v| v * v).sum::<f64>() / resid.len() as f64).sqrt();
        let rates_d: Vec<f64> = idx.iter().map(|&i| rdown_of[i]).collect();
        let a_down = fixed_effects_1(&rates_d, &obs, &times).map(|(ad, _, _, _)| ad);
        for (k, &i) in idx.iter().enumerate() {
            resid_slot[i] = Some(resid[k]);
            modeled[i][1] = resid[k];
        }
        let ref_med = {
            let mut rs: Vec<f64> = refs.clone();
            rs.sort_by(f64::total_cmp);
            rs[rs.len() / 2]
        };
        let ref_min = refs.iter().cloned().fold(f64::INFINITY, f64::min);
        let ref_max = refs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let obs_min = obs.iter().cloned().fold(f64::INFINITY, f64::min);
        let obs_max = obs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let a_down_str = match a_down {
            Some(v) => format!("{v:.4e}"),
            None => "pending".to_string(),
        };
        eprintln!(
            "{tag} station {st}: {n_st} samples, obs {obs_min:.3e}..{obs_max:.3e} Hz, ref {ref_min:.3e}..{ref_med:.3e}..{ref_max:.3e} Hz — obs = A·ṙ₂w + B_Pass: A {a_full:.4e} Hz/(m/s) (≈ +f/c), residual RMS {rms_full:.3e} Hz; downlink-only A {a_down} Hz/(m/s) (≈ 2× — the uplink leg is carried)",
            n_st = times.len(),
            a_down = a_down_str,
        );
    }
    let unset = resid_slot.iter().filter(|s| s.is_none()).count();
    if unset > 0 {
        eprintln!("{tag} {unset} residuals without fit — discarded (0 honored)");
        let mut keep = Vec::new();
        for (i, m) in modeled.iter().enumerate() {
            if resid_slot[i].is_some() {
                keep.push(*m);
            }
        }
        modeled = keep;
    }
    let out = witness.residuum_path;
    let bin = write_p11r_bin(&modeled);
    if std::fs::write(out, &bin).is_err() {
        eprintln!("{tag} write {out} void");
        return;
    }
    match parse_p11r_bin(&bin) {
        Some(parsed) if parsed.len() == modeled.len() => {
            eprintln!(
                "{tag} {out}: {} residual samples, {}..{}, {:.0} B — roundtrip parses",
                parsed.len(),
                jd_date(parsed[0][0]),
                jd_date(parsed[parsed.len() - 1][0]),
                bin.len()
            );
        }
        _ => eprintln!("{tag} {out}: roundtrip parse void — the series stays unverified"),
    }

    for st in &stations {
        let mut tw: Vec<(f64, f64)> = Vec::new();
        let mut th: Vec<(f64, f64)> = Vec::new();
        let mut th_cells: Vec<(i64, usize)> = Vec::new();
        let mut cell_map: BTreeMap<i64, usize> = BTreeMap::new();
        for m in &modeled {
            if m[5] as i64 != *st {
                continue;
            }
            if !m[1].is_finite() || m[1].abs() > BEAT_BOUND {
                continue;
            }
            let mode = m[7] as i64;
            if mode == 12 && m[5] as i64 == m[6] as i64 {
                tw.push((m[0], m[1]));
            } else if (mode == 13 || mode == 14) && m[5] as i64 != m[6] as i64 {
                th.push((m[0], m[1]));
                *cell_map.entry(m[6] as i64).or_default() += 1;
            }
        }
        for (txx, c) in cell_map {
            th_cells.push((txx, c));
        }
        th_cells.sort_unstable();
        if th.is_empty() {
            continue;
        }
        th.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tsv: Vec<f64> = th.iter().map(|p| p.0).collect();
        let gaps = [120.0, 600.0, 3600.0];
        let run_line: Vec<String> = gaps
            .iter()
            .map(|g| {
                let (runs, max_len, covered) = run_stats(&tsv, *g, MIN_BLOCK);
                format!("{g:.0}-s gap: {runs} runs, max {max_len}, {covered} samples in runs")
            })
            .collect();
        eprintln!(
            "{tag} station {st} split: two-way n={}, three-way n={} ({}) — {}",
            tw.len(),
            th.len(),
            th_cells
                .iter()
                .map(|(txx, c)| format!("×{txx} {c}"))
                .collect::<Vec<_>>()
                .join(", "),
            run_line.join("; ")
        );
        let tw_ts: Vec<f64> = tw.iter().map(|p| p.0).collect();
        let tw_vs: Vec<f64> = tw.iter().map(|p| p.1).collect();
        let th_ts: Vec<f64> = th.iter().map(|p| p.0).collect();
        let th_vs: Vec<f64> = th.iter().map(|p| p.1).collect();
        let (tw_dts, tw_dvs) = detrend_blocks(&tw_ts, &tw_vs, GAP_BLOCK_S, MIN_BLOCK);

        let th_gap = 600.0;
        let (th_dts, th_dvs) = detrend_blocks(&th_ts, &th_vs, th_gap, MIN_BLOCK);
        if tw_dts.len() < MIN_CELL {
            eprintln!(
                "{tag} station {st} split: two-way scan too short ({n_tw} detrended samples, 0 honored) — three-way scan {n_th} detrended samples",
                n_tw = tw_dts.len(),
                n_th = th_dts.len()
            );
            continue;
        }
        let (tw_fp, tw_pp) = ls_peak(&tw_dts, &tw_dvs, LS_FLO, LS_FHI, LS_STEP);
        let (_, tw_alias) = ls_peak(&tw_dts, &tw_dvs, F_ALIAS, F_ALIAS, 1e-12);
        let mut floor: Vec<f64> = Vec::new();
        let mut f = FLOOR_FLO;
        while f <= FLOOR_FHI {
            let (_, p) = ls_peak(&tw_dts, &tw_dvs, f, f, 1e-12);
            floor.push(p);
            f += LS_STEP;
        }
        floor.sort_by(f64::total_cmp);
        let fmed = floor[floor.len() / 2];
        let mut floor_th: Vec<f64> = Vec::new();
        let mut f = FLOOR_FLO;
        while f <= FLOOR_FHI {
            let (_, p) = ls_peak(&th_dts, &th_dvs, f, f, 1e-12);
            floor_th.push(p);
            f += LS_STEP;
        }
        floor_th.sort_by(f64::total_cmp);
        let fmed_th = floor_th[floor_th.len() / 2];
        if th_dts.len() >= MIN_CELL {
            let (th_fp, th_pp) = ls_peak(&th_dts, &th_dvs, LS_FLO, LS_FHI, LS_STEP);
            let (_, th_alias) = ls_peak(&th_dts, &th_dvs, F_ALIAS, F_ALIAS, 1e-12);
            eprintln!(
                "{tag} station {st} split scan: two-way (n={n_tw}) peak {tw_fp:.5} Hz (A {tw_a:.2e} Hz, alias {tw_alias:.1}× own local floor), three-way 600-s blocks (n={n_th}) peak {th_fp:.5} Hz (A {th_a:.2e} Hz, alias {th_alias:.1}× own local floor)",
                n_tw = tw_dts.len(),
                n_th = th_dts.len(),
                tw_a = (2.0 * tw_pp / tw_dts.len() as f64).sqrt(),
                th_a = (2.0 * th_pp / th_dts.len() as f64).sqrt(),
                tw_alias = tw_alias / fmed,
                th_alias = th_alias / fmed_th,
            );
        } else {
            let th_rms = (th.iter().map(|p| p.1 * p.1).sum::<f64>() / th.len() as f64).sqrt();
            let tw_rms = (tw.iter().map(|p| p.1 * p.1).sum::<f64>() / tw.len() as f64).sqrt();
            eprintln!(
                "{tag} station {st} split: three-way 600-s blocks too short ({n_th} detrended samples) — singles as consistency points: residual RMS two-way {tw_rms:.3e} Hz vs three-way {th_rms:.3e} Hz; two-way scan (n={n_tw}): peak {tw_fp:.5} Hz, alias {tw_alias:.1}× local floor",
                n_th = th_dts.len(),
                n_tw = tw_dts.len(),
                tw_alias = tw_alias / fmed,
            );
        }
    }

    let mut keys: Vec<(i64, i64, i64)> = cells.keys().copied().collect();
    keys.sort_unstable();
    for (rx, tx, mode) in keys {
        if !(11..=14).contains(&mode) || dsn_station(rx).is_none() {
            continue;
        }
        if mode >= 12 && dsn_station(tx).is_none() {
            continue;
        }
        let n_cell = cells[&(rx, tx, mode)].0;
        if n_cell < MIN_CELL {
            continue;
        }
        let ts: Vec<f64> = modeled
            .iter()
            .filter(|m| m[5] as i64 == rx && m[6] as i64 == tx && m[7] as i64 == mode)
            .map(|m| m[0])
            .collect();
        let vs: Vec<f64> = modeled
            .iter()
            .filter(|m| m[5] as i64 == rx && m[6] as i64 == tx && m[7] as i64 == mode)
            .map(|m| m[1])
            .collect();
        if ts.len() != n_cell {
            continue;
        }
        let mname = match mode {
            11 => "Einweg",
            12 => "Zweiweg",
            13 => "Dreiweg",
            14 => "Dreiweg-koh",
            _ => "sonst",
        };
        let gap = if mode == 13 || mode == 14 {
            600.0
        } else {
            GAP_BLOCK_S
        };
        let gname = if mode == 13 || mode == 14 {
            " (600-s blocks)"
        } else {
            ""
        };
        band_scan(
            tag,
            &format!("{rx}×{tx} Mode {mode} ({mname}){gname}"),
            &ts,
            &vs,
            gap,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn witness_source_names_registered_raw_odf_assets() {
        let expected = [
            ("pioneer10_daily", OdfAsset::Pioneer10),
            ("galileo_e1", OdfAsset::Galileo),
        ];
        for (name, asset) in expected {
            let w = witness_source(name).expect("registered body resolves");
            assert_eq!(w.body, name);
            assert_eq!(w.asset, asset);
            assert!(w.residuum_path.ends_with(".bin"));
        }
        assert!(witness_source("unregistered_body").is_none());
    }
}
