use crate::archivar::inflate::gunzip;
use crate::archivar::rinex::{
    RinexFileType, crx2rnx, ecef_to_geodetic, is_hatanaka, parse_rinex_header, parse_rinex_nav_gps,
    parse_rinex_nav_gps3, parse_rinex_obs, receiver_ellipsoid_for_compiler,
};

pub const PRES_POSITION: u32 = 1 << 0;
pub const PRES_FREQ: u32 = 1 << 1;
pub const PRES_BIN_WIDTH: u32 = 1 << 2;

pub const fn obs_pack(obs: [u8; 2]) -> u32 {
    (obs[0] as u32) << 8 | obs[1] as u32
}

pub const OBS_L1: u32 = obs_pack(*b"L1");
pub const OBS_L2: u32 = obs_pack(*b"L2");
pub const OBS_L5: u32 = obs_pack(*b"L5");
pub const OBS_C1: u32 = obs_pack(*b"C1");
pub const OBS_P1: u32 = obs_pack(*b"P1");
pub const OBS_C2: u32 = obs_pack(*b"C2");
pub const OBS_P2: u32 = obs_pack(*b"P2");
pub const OBS_C5: u32 = obs_pack(*b"C5");
pub const OBS_S1: u32 = obs_pack(*b"S1");
pub const OBS_S2: u32 = obs_pack(*b"S2");
pub const OBS_S5: u32 = obs_pack(*b"S5");

pub struct CorsRecord {
    pub epoch: f64,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub alt: Option<f64>,
    pub freq: f64,
    pub bin_width: f64,
    pub value: f64,
    pub sat: [u8; 3],
    pub obs: [u8; 2],
    pub station: u32,
    pub present: u32,
}

pub fn pack_station(name: &str) -> u32 {
    let mut b = [b' '; 4];
    for (i, c) in name.bytes().take(4).enumerate() {
        b[i] = c.to_ascii_uppercase();
    }
    (b[0] as u32) << 24 | (b[1] as u32) << 16 | (b[2] as u32) << 8 | b[3] as u32
}

pub fn station_of(packed: u32) -> String {
    let b = [
        ((packed >> 24) & 0xff) as u8,
        ((packed >> 16) & 0xff) as u8,
        ((packed >> 8) & 0xff) as u8,
        (packed & 0xff) as u8,
    ];
    String::from_utf8_lossy(&b).trim_end().to_string()
}

pub fn satellite_of(sat: [u8; 3]) -> String {
    String::from_utf8_lossy(&sat).trim_end().to_string()
}

fn sat_bytes(sat: &str) -> [u8; 3] {
    let b = sat.as_bytes();
    let mut out = [b' '; 3];
    for (i, c) in b.iter().take(3).enumerate() {
        out[i] = *c;
    }
    out
}

fn gps_sat(prn: u32) -> [u8; 3] {
    let s = format!("G{prn:02}");
    sat_bytes(&s)
}

fn obs_pair(obs: &str) -> [u8; 2] {
    let b = obs.as_bytes();
    let first = match b.first() {
        Some(v) => *v,
        None => b' ',
    };
    let second = match b.get(1) {
        Some(v) => *v,
        None => b' ',
    };
    [first, second]
}

pub fn parse_rinex_records(
    bytes: &[u8],
    lsk: &crate::lsk::LeapSeconds,
    ellipsoid: Option<(f64, f64)>,
) -> Option<Vec<CorsRecord>> {
    let decoded = if bytes.starts_with(&[0x1f, 0x8b]) {
        gunzip(bytes)?
    } else {
        bytes.to_vec()
    };
    let raw_text = String::from_utf8_lossy(&decoded).into_owned();
    let expanded = if is_hatanaka(&raw_text) {
        crx2rnx(&raw_text)?
    } else {
        raw_text
    };
    let text = expanded.as_str();
    let header = parse_rinex_header(text)?;
    let position = ellipsoid.and_then(|(a, e2)| {
        header
            .approx_pos_xyz
            .and_then(|(x, y, z)| ecef_to_geodetic(x, y, z, a, e2))
    });
    let station = pack_station(&header.marker_name);
    let present = if position.is_some() { PRES_POSITION } else { 0 };
    let (lat, lon, alt) = match position {
        Some(p) => (Some(p.0), Some(p.1), Some(p.2)),
        None => (None, None, None),
    };
    let mut records = Vec::new();
    match header.file_type {
        RinexFileType::Observation => {
            let n_obs = header.obs_types.len();
            for e in parse_rinex_obs(text, n_obs) {
                let Some(epoch) = lsk.unix_to_tdb(e.epoch_unix) else {
                    continue;
                };
                for sat in &e.sats {
                    let sat_id = sat_bytes(&sat.sat);
                    for (i, v) in sat.values.iter().enumerate() {
                        let Some(value) = v else { continue };
                        if !value.is_finite() {
                            continue;
                        }
                        let Some(obs_name) = header.obs_types.get(i) else {
                            continue;
                        };
                        let obs = obs_pair(obs_name);
                        records.push(CorsRecord {
                            epoch,
                            lat,
                            lon,
                            alt,
                            freq: 0.0,
                            bin_width: 0.0,
                            value: *value,
                            sat: sat_id,
                            obs,
                            station,
                            present,
                        });
                    }
                }
            }
        }
        RinexFileType::Navigation => {
            let navs = if header.version >= 3.0 {
                parse_rinex_nav_gps3(text)
            } else {
                parse_rinex_nav_gps(text)
            };
            for n in navs {
                let Some(epoch) = lsk.unix_to_tdb(n.epoch_unix) else {
                    continue;
                };
                records.push(CorsRecord {
                    epoch,
                    lat,
                    lon,
                    alt,
                    freq: 0.0,
                    bin_width: 0.0,
                    value: n.a0,
                    sat: gps_sat(n.prn),
                    obs: *b"a0",
                    station,
                    present,
                });
            }
        }
        RinexFileType::Unknown => return None,
    }
    if records.is_empty() {
        None
    } else {
        Some(records)
    }
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let lsk = crate::archivar::embedded_lsk()?;
    let ellipsoid = receiver_ellipsoid_for_compiler("cors_rinex_compiler");
    let records = parse_rinex_records(bytes, &lsk, ellipsoid)?;
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        out.push((r.epoch, r.value, obs_pack(r.obs)));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs_file() -> String {
        let mut s = String::new();
        s.push_str(
            "     2.11           OBSERVATION DATA    G (GPS)             RINEX VERSION / TYPE\n",
        );
        s.push_str(&format!("{:60}{:>20}\n", "1LSU", "MARKER NAME"));
        s.push_str(
            "  4100516.2851  -455185.4244   4404346.7061                  APPROX POSITION XYZ\n",
        );
        s.push_str(
            "        0.0000        0.0000        0.0000                  ANTENNA: DELTA H/E/N\n",
        );
        s.push_str(
            "     2    C1    L1                                          # / TYPES OF OBSERV\n",
        );
        s.push_str("    30.0000                                                  INTERVAL\n");
        s.push_str(
            "                                                            END OF HEADER       \n",
        );
        let epoch = format!(
            "{:>3}{:>3}{:>3}{:>3}{:>3}{:>11.7}{:>3}{:>3}G01G02",
            24i64, 1i64, 4i64, 0i64, 0i64, 0.0, 0i64, 2i64
        );
        s.push_str(&epoch);
        s.push('\n');
        let cell = |v: Option<f64>| -> String {
            match v {
                Some(x) => format!("{x:>14.3}  "),
                None => "                ".to_string(),
            }
        };
        s.push_str(&format!(
            "{}{}\n",
            cell(Some(21345678.123)),
            cell(Some(-12345678.123))
        ));
        s.push_str(&format!("{}{}\n", cell(None), cell(Some(-12345679.123))));
        s
    }

    #[test]
    fn raw_rinex_obs_yields_measured_records() {
        let lsk = crate::lsk::LeapSeconds {
            delta_t_a: 32.184,
            deltas: vec![(0.0, -1e12)],
        };
        let records =
            parse_rinex_records(obs_file().as_bytes(), &lsk, Some((6_378_137.0, 6.694e-3)))
                .expect("raw RINEX parses");
        assert_eq!(records.len(), 3);
        assert_eq!(station_of(records[0].station), "1LSU");
        assert_eq!(records[0].sat, *b"G01");
        assert_eq!(records[0].obs, *b"C1");
        assert!((records[0].value - 21345678.123).abs() < 1e-3);
        assert_eq!(records[0].present & PRES_POSITION, PRES_POSITION);
    }

    #[test]
    fn parse_series_emits_epoch_value_comp() {
        let lsk = crate::lsk::LeapSeconds {
            delta_t_a: 32.184,
            deltas: vec![(0.0, -1e12)],
        };
        let records = parse_rinex_records(obs_file().as_bytes(), &lsk, None).expect("parses");
        assert!(records.iter().any(|r| obs_pack(r.obs) == OBS_C1));
        assert!(records.iter().any(|r| obs_pack(r.obs) == OBS_L1));
    }

    #[test]
    fn foreign_or_empty_rinex_is_void() {
        assert!(
            parse_rinex_records(
                b"X",
                &crate::lsk::LeapSeconds {
                    delta_t_a: 0.0,
                    deltas: vec![]
                },
                None
            )
            .is_none()
        );
        assert!(
            parse_rinex_records(
                b"",
                &crate::lsk::LeapSeconds {
                    delta_t_a: 0.0,
                    deltas: vec![]
                },
                None
            )
            .is_none()
        );
    }
}
