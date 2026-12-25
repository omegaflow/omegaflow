use std::collections::HashMap;

use omegaflow::archivar::{
    BodyEphemeris, ExactKernelPaths, body_barycenter_position, body_fixed_to_icrs,
    body_fixed_to_icrs_smooth, body_fixed_vector_to_icrs, body_orientation_angles, embedded_lsk,
    load_exact_ephemeris_path,
};

const EPOCH_UNIX: f64 = 946728000.0;

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn load(path: &str, name: &str, kernels: &ExactKernelPaths) -> Option<BodyEphemeris> {
    load_exact_ephemeris_path(path, name, kernels).ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kernels = ExactKernelPaths::from_args(&args);
    let body_path = arg_value(&args, "--body-bin")
        .or_else(|| arg_value(&args, "--body-slice"))
        .or_else(|| arg_value(&args, "--body-spk"));
    let origin_path = arg_value(&args, "--origin-bin")
        .or_else(|| arg_value(&args, "--origin-slice"))
        .or_else(|| arg_value(&args, "--origin-spk"));
    let (Some(body), Some(origin_body), Some(body_path), Some(origin_path)) = (
        arg_value(&args, "--body"),
        arg_value(&args, "--origin"),
        body_path,
        origin_path,
    ) else {
        println!(
            "usage: pck_subeobserver_probe --body <name> --body-slice <slice|spk> --origin <name> --origin-slice <slice|spk> [--pck <raw.tpc>]"
        );
        return;
    };
    let epoch_unix = arg_value(&args, "--unix")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(EPOCH_UNIX);
    let ref_lon = arg_value(&args, "--ref-lon")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite());
    let ref_lat = arg_value(&args, "--ref-lat")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite());
    let (Some(body_eph), Some(origin_eph)) = (
        load(&body_path, &body, &kernels),
        load(&origin_path, &origin_body, &kernels),
    ) else {
        println!("an exact ephemeris reads unparsed — the sub-observer point stays unmeasured");
        return;
    };
    let Some(lsk) = embedded_lsk() else {
        println!("the embedded LSK carries no naif0012 table — the TDB axis stays unconverted");
        return;
    };
    let Some(tdb) = lsk.unix_to_tdb(epoch_unix) else {
        println!("the epoch reads void on the leap table");
        return;
    };
    let mut map: HashMap<String, BodyEphemeris> = HashMap::new();
    map.insert(origin_body.clone(), origin_eph);
    map.insert(body.clone(), body_eph);
    let (Some(origin_bc), Some(body_bc)) = (
        body_barycenter_position(&origin_body, tdb, &map),
        body_barycenter_position(&body, tdb, &map),
    ) else {
        println!("a barycenter is pending (nicht_gemessen) at the epoch");
        return;
    };
    let Some(origin) = body_fixed_vector_to_icrs(&body, [0.0, 0.0, 0.0], tdb, &map) else {
        println!("the body-fixed frame is pending (nicht_gemessen) at the epoch");
        return;
    };
    let scale = 1.0e6;
    let mut rot = [[0.0_f64; 3]; 3];
    for i in 0..3 {
        let mut e = [0.0_f64; 3];
        e[i] = scale;
        let Some(f) = body_fixed_vector_to_icrs(&body, e, tdb, &map) else {
            println!("the body-fixed frame is pending (nicht_gemessen) along axis {i}");
            return;
        };
        for row in 0..3 {
            rot[row][i] = (f[row] - origin[row]) / scale;
        }
    }
    let to_origin = [
        origin_bc[0] - body_bc[0],
        origin_bc[1] - body_bc[1],
        origin_bc[2] - body_bc[2],
    ];
    let body_fixed = [
        rot[0][0] * to_origin[0] + rot[1][0] * to_origin[1] + rot[2][0] * to_origin[2],
        rot[0][1] * to_origin[0] + rot[1][1] * to_origin[1] + rot[2][1] * to_origin[2],
        rot[0][2] * to_origin[0] + rot[1][2] * to_origin[1] + rot[2][2] * to_origin[2],
    ];
    let n = (body_fixed[0] * body_fixed[0]
        + body_fixed[1] * body_fixed[1]
        + body_fixed[2] * body_fixed[2])
        .sqrt();
    if !n.is_finite() || n <= 0.0 {
        println!("the body-fixed direction is not a vector");
        return;
    }
    let lon = (body_fixed[1].atan2(body_fixed[0])).to_degrees();
    let lat = (body_fixed[2] / n).asin().to_degrees();
    let ra = (to_origin[1].atan2(to_origin[0])).to_degrees() / 15.0;
    let dec = (to_origin[2] / n).asin().to_degrees();
    println!("geocentric astrometric RA {ra:.4} h DEC {dec:.4} deg");
    println!("distance {origin_body}-{body} {:.1} km", n / 1000.0);
    if let Some(e) = map.get(&body) {
        let slices = e.exact.as_ref().map_or(0, |x| x.slice_count());
        println!("exact {body}: {slices} slices");
        let jd = tdb / 86400.0 + 2451545.0;
        if let Some((ra, dec, w)) = body_orientation_angles(e, jd) {
            println!("code orientation at jd {jd:.5}: ra {ra:.4} dec {dec:.4} w {w:.4}");
            let m = omegaflow::archivar::ephemeris::rotation_matrix_from_angles(ra, dec, w);
            let mut worst = 0.0_f64;
            for row in 0..3 {
                for col in 0..3 {
                    worst = worst.max((rot[row][col] - m[row * 3 + col]).abs());
                }
            }
            println!(
                "matrix from the exact frame vs matrix from the angles: {worst:.3e} per element"
            );
        } else {
            println!("orientation pending (nicht_gemessen) (pending) — pass --pck <raw.tpc>");
        }
    }
    println!("sub-{origin_body} point at unix {epoch_unix}: lon {lon:.6} lat {lat:.6} (ours)");
    let (Some(ref_lon), Some(ref_lat)) = (ref_lon, ref_lat) else {
        println!(
            "reference: pending (nicht_gemessen) — pass both --ref-lon and --ref-lat to compare against an external value"
        );
        return;
    };
    println!(
        "reference: lon {ref_lon:.6} lat {ref_lat:.6} → dlon {:.6} dlat {:.6} deg",
        lon - ref_lon,
        lat - ref_lat
    );
    if let Some(s) = body_fixed_to_icrs_smooth(&body, ref_lat, ref_lon, 0.0, tdb, &map) {
        let v = [s[0] - body_bc[0], s[1] - body_bc[1], s[2] - body_bc[2]];
        let vn = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let to = [to_origin[0], to_origin[1], to_origin[2]];
        let tn = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
        let cos = (v[0] * to[0] + v[1] * to[1] + v[2] * to[2]) / (vn * tn);
        println!(
            "smooth path: the reference surface point sits {:.6} deg from the {origin_body} direction",
            cos.clamp(-1.0, 1.0).acos().to_degrees()
        );
    } else {
        println!("smooth path: the reference surface point is pending (nicht_gemessen)");
    }
    if let (Some(m), Some(s)) = (
        body_fixed_to_icrs(&body, ref_lat, ref_lon, 0.0, tdb, &map),
        body_fixed_to_icrs_smooth(&body, ref_lat, ref_lon, 0.0, tdb, &map),
    ) {
        let d = [m[0] - s[0], m[1] - s[1], m[2] - s[2]];
        let dn = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let sn = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
        println!(
            "matrix path vs polynomial path: {:.6} deg apart",
            (dn / sn).asin().to_degrees()
        );
    }
}
