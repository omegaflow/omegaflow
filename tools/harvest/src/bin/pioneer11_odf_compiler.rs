use omegaflow::odf::{OdfAsset, load_odf_asset};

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

fn band_scan(label: &str, ts: &[f64], vs: &[f64]) {
    if ts.len() < 500 {
        eprintln!(
            "p11-odf   {label}: {} samples — too short (0 honored)",
            ts.len()
        );
        return;
    }

    let mut dts: Vec<f64> = Vec::new();
    let mut dvs: Vec<f64> = Vec::new();
    let mut lo = 0usize;
    while lo < ts.len() {
        let mut hi = lo + 1;
        while hi < ts.len() && ts[hi] - ts[hi - 1] <= 120.0 {
            hi += 1;
        }
        if hi - lo >= 4 {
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
    let (fp, pp) = ls_peak(&dts, &dvs, 0.0004, 0.0012, 0.00002);
    let mut pows: Vec<f64> = Vec::new();
    let mut f = 0.0004;
    while f <= 0.0012 {
        let (_, p) = ls_peak(&dts, &dvs, f, f, 1e-12);
        pows.push(p);
        f += 0.00002;
    }
    pows.sort_by(f64::total_cmp);
    let floor = pows[pows.len() / 2];
    eprintln!(
        "p11-odf   {label}: n={}, peak {:.5} Hz ({:.1}× floor), A = {:.2e} Hz",
        dts.len(),
        fp,
        pp / floor,
        (2.0 * pp / dts.len() as f64).sqrt()
    );
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let loaded = match load_odf_asset(OdfAsset::Pioneer11) {
        Ok(loaded) => loaded,
        Err(reason) => {
            eprintln!("pioneer11 raw ODF void ({reason}) — the series stays unwritten (0 honored)");
            if ci_mode {
                std::process::exit(1);
            }
            return;
        }
    };
    for name in &loaded.missing {
        eprintln!("pioneer11 raw ODF source absent: {name}");
    }
    let merged = loaded.rows;
    eprintln!(
        "pioneer11 raw ODF: {} sources, {} parsed, {} kept ({} skipped)",
        loaded.census.sources, loaded.census.parsed, loaded.census.kept, loaded.census.skipped
    );
    if merged.is_empty() {
        eprintln!("no P11-ODF samples — the series stays unwritten (0 honored)");
        if ci_mode {
            std::process::exit(1);
        }
        return;
    }
    let d0 = merged[0];
    let d1 = merged[merged.len() - 1];
    eprintln!(
        "{} samples, {:.0}..{:.0} (tdb), raw ODF sources read at runtime",
        merged.len(),
        d0[0],
        d1[0]
    );

    let mut per: std::collections::BTreeMap<(i64, i64), (Vec<f64>, Vec<f64>)> =
        std::collections::BTreeMap::new();
    for r in &merged {
        if r[8] < 2.0 {
            continue;
        }
        per.entry((r[3] as i64, r[5] as i64))
            .or_default()
            .0
            .push(r[0]);
        per.entry((r[3] as i64, r[5] as i64))
            .or_default()
            .1
            .push(r[1]);
    }
    let mut keys: Vec<(i64, i64)> = per.keys().copied().collect();
    keys.sort();
    for (st, dt) in keys {
        let (ts, vs) = &per[&(st, dt)];
        let mname = match dt {
            11 => "Einweg",
            12 => "Zweiweg",
            13 => "Dreiweg",
            14 => "Dreiweg-koh",
            _ => "sonst",
        };
        band_scan(&format!("Station {st} Mode {dt} ({mname})"), ts, vs);
    }
    let mut tx: Vec<(i64, i64, usize)> = Vec::new();
    let mut per2: std::collections::BTreeMap<(i64, i64), usize> = std::collections::BTreeMap::new();
    for r in &merged {
        if r[8] < 2.0 {
            continue;
        }
        *per2.entry((r[3] as i64, r[4] as i64)).or_default() += 1;
    }
    for ((rx, txx), c) in per2 {
        tx.push((rx, txx, c));
    }
    tx.sort();
    for (rx, txx, c) in tx {
        if c >= 500 {
            eprintln!("p11-odf   Empfang {rx} × Sende {txx}: {c} Samples");
        }
    }
}
