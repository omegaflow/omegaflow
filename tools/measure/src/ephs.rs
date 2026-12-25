use std::collections::HashMap;

use omegaflow::archivar::eop;
use omegaflow::archivar::ephemeris::body_table;
use omegaflow::archivar::ephemeris_slice::{Slice, chain_position, read_container};
use omegaflow::archivar::pck::{PckBody, parse as parse_pck};
use omegaflow::archivar::{J2000_EPOCH, embedded_lsk};
use omegaflow::mathematikerin::receiver::itrf_to_icrs;

pub fn body_name(id: i32) -> Option<String> {
    body_table()
        .into_iter()
        .find(|(bid, _)| *bid == id)
        .map(|(_, body)| body.name)
}

pub struct SliceEph {
    slices: Vec<Slice>,
    ids: HashMap<String, i32>,
    pck: HashMap<i32, PckBody>,
}

impl SliceEph {
    pub fn load(paths: &[String], pck_text: Option<&str>) -> Option<Self> {
        let mut slices = Vec::new();
        for path in paths {
            let mut part = read_container(path).ok()?;
            slices.append(&mut part);
        }
        if slices.is_empty() {
            return None;
        }
        let mut ids = HashMap::new();
        for (id, body) in body_table() {
            ids.insert(body.name, id);
        }
        let pck = match pck_text {
            Some(text) => parse_pck(None, Some(text)),
            None => HashMap::new(),
        };
        Some(Self { slices, ids, pck })
    }

    pub fn has_body(&self, body: &str) -> bool {
        self.ids.contains_key(body)
    }

    pub fn position_m(&self, body: &str, tdb: f64) -> Option<[f64; 3]> {
        let target = *self.ids.get(body)?;
        let p = chain_position(&self.slices, target, tdb)?;
        Some([p[0] * 1000.0, p[1] * 1000.0, p[2] * 1000.0])
    }

    pub fn pck_body(&self, body: &str) -> Option<&PckBody> {
        let id = *self.ids.get(body)?;
        self.pck.get(&id)
    }

    pub fn radius_m(&self, body: &str) -> Option<f64> {
        let r = self.pck_body(body)?.radii_m?;
        (r[0].is_finite() && r[0] > 0.0).then_some(r[0])
    }

    pub fn geodetic_body_fixed_m(
        &self,
        body: &str,
        lat: f64,
        lon: f64,
        alt: f64,
    ) -> Option<[f64; 3]> {
        if !lat.is_finite() || !lon.is_finite() || !alt.is_finite() {
            return None;
        }
        let bp = self.pck_body(body)?;
        let radii = bp.radii_m?;
        let a = radii[0];
        if !(a.is_finite() && a > 0.0) {
            return None;
        }
        let f = bp.flattening()?;
        let e2 = f * (2.0 - f);
        let lr = lat.to_radians();
        let nr = lon.to_radians();
        let sl = lr.sin();
        let n = a / (1.0 - e2 * sl * sl).sqrt();
        let rb_scale = if a > 0.0 { radii[1] / a } else { 1.0 };
        Some([
            (n + alt) * lr.cos() * nr.cos(),
            (n + alt) * lr.cos() * nr.sin() * rb_scale,
            (n * (1.0 - e2) + alt) * sl,
        ])
    }

    pub fn station_position_m(
        &self,
        body: &str,
        lat: f64,
        lon: f64,
        alt: f64,
        tdb: f64,
    ) -> Option<[f64; 3]> {
        let xyz = self.geodetic_body_fixed_m(body, lat, lon, alt)?;
        let body_pos = self.position_m(body, tdb)?;
        let direction = self.body_fixed_direction_to_icrs(body, xyz, tdb)?;
        Some([
            body_pos[0] + direction[0],
            body_pos[1] + direction[1],
            body_pos[2] + direction[2],
        ])
    }

    pub fn body_fixed_direction_to_icrs(
        &self,
        body: &str,
        xyz: [f64; 3],
        tdb: f64,
    ) -> Option<[f64; 3]> {
        let bp = self.pck_body(body)?;
        if self.ids.get(body) == Some(&399) {
            let lsk = embedded_lsk()?;
            let unix_utc = lsk.tdb_to_unix(tdb)?;
            let mjd_utc = unix_utc / 86400.0 + 40587.0;
            let eop = eop::kernel()?.at(mjd_utc)?;
            let ut1_jd = (unix_utc + eop.ut1_utc_s) / 86400.0 + 2440587.5;
            let tdb_jd = tdb / 86400.0 + J2000_EPOCH;
            let km = [xyz[0] / 1000.0, xyz[1] / 1000.0, xyz[2] / 1000.0];
            let r = itrf_to_icrs(km, ut1_jd, tdb_jd, &eop)?;
            return Some([r[0] * 1000.0, r[1] * 1000.0, r[2] * 1000.0]);
        }
        let jd = tdb / 86400.0 + J2000_EPOCH;
        let tc = (jd - J2000_EPOCH) / 36525.0;
        let ra = bp.pole_ra_at(tc)?;
        let dec = bp.pole_dec_at(tc)?;
        let pm = bp.pm_at(jd - J2000_EPOCH)?;
        let a = (90.0 + ra).to_radians();
        let d = (90.0 - dec).to_radians();
        let w = pm.to_radians();
        let (sw, cw) = w.sin_cos();
        let (sa, ca) = a.sin_cos();
        let (sd, cd) = d.sin_cos();
        let xt = xyz[0] * cw - xyz[1] * sw;
        let yt = xyz[0] * sw + xyz[1] * cw;
        let yp = yt * cd - xyz[2] * sd;
        Some([xt * ca - yp * sa, xt * sa + yp * ca, yt * sd + xyz[2] * cd])
    }

    pub fn station_icrs(
        &self,
        name: &str,
        lat: f64,
        lon: f64,
        alt: f64,
        tdb: f64,
    ) -> Option<[f64; 3]> {
        self.station_position_m(name, lat, lon, alt, tdb)
    }
}
