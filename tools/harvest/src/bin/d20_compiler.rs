use omegaflow::cdn::keep_local;

const ERDDAP_URL: &str = "https://data.pmel.noaa.gov/pmel/erddap/tabledap/pmelTaoDyIso.csv?time,longitude,latitude,station,ISO_6,QI_5006&latitude>=-2&latitude<=2&longitude>=200&longitude<=280&time>={d_start}&time<={d_end}";
const COASTWATCH_URL: &str = "https://coastwatch.pfeg.noaa.gov/erddap/tabledap/pmelTaoDyIso.csv?time%2Clongitude%2Clatitude%2Cstation%2CISO_6%2CQI_5006&latitude%3E=-2&latitude%3C=2&longitude%3E=200&longitude%3C=280&time%3E={d_start}&time%3C={d_end}";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let out = match arg_value(&args, "--out") {
        Some(v) => v,
        None => "d20_thermocline.csv".to_string(),
    };
    let time_start = match arg_value(&args, "--time-start") {
        Some(v) => v,
        None => {
            eprintln!("--time-start <ISO UTC> absent — the d20 window is named, never defaulted");
            std::process::exit(2);
        }
    };
    let time_stop = match arg_value(&args, "--time-stop") {
        Some(v) => v,
        None => {
            eprintln!("--time-stop <ISO UTC> absent — the d20 window is named, never defaulted");
            std::process::exit(2);
        }
    };
    let body = match arg_value(&args, "--input") {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("read {} returned void: {}", path, e);
                std::process::exit(1);
            }
        },
        None => {
            let url = ERDDAP_URL
                .replace("{d_start}", &time_start)
                .replace("{d_end}", &time_stop);
            let cw = COASTWATCH_URL
                .replace("{d_start}", &time_start)
                .replace("{d_end}", &time_stop);
            match omegaflow::archivar::fetch_raw(&url, None, &[]) {
                Some(b) => b,
                None => {
                    eprintln!("d20 direct fetch void — falling back to the CoastWatch mirror");
                    match omegaflow::archivar::fetch_raw(&cw, None, &[]) {
                        Some(b) => b,
                        None => {
                            eprintln!("d20 fetch from {} returned void", cw);
                            std::process::exit(1);
                        }
                    }
                }
            }
        }
    };
    let mut rows: Vec<(String, String, f64, f64, f64)> = Vec::new();
    let mut line_n = 0;
    for line in body.lines() {
        line_n += 1;
        if line_n <= 2 {
            continue;
        }
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 6 {
            continue;
        }
        let iso: f64 = match cols[4].trim().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        if !iso.is_finite() || iso.abs() >= 1.0e20 {
            continue;
        }
        if iso <= 0.0 || iso > 500.0 {
            continue;
        }
        let qi: f64 = match cols[5].trim().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        if qi > 2.5 {
            continue;
        }
        let lon: f64 = match cols[1].trim().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let lat: f64 = match cols[2].trim().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        rows.push((
            cols[0].trim().to_string(),
            cols[3].trim().to_string(),
            lon,
            lat,
            iso,
        ));
    }
    if rows.len() < 200 {
        eprintln!(
            "d20 harvest carries only {} rows — the strip is incomplete, no file written",
            rows.len()
        );
        std::process::exit(1);
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut csv = String::from("time,station,lon,lat,iso_6\n");
    for (t, st, lon, lat, iso) in &rows {
        csv.push_str(&format!("{},{},{},{},{}\n", t, st, lon, lat, iso));
    }
    if let Err(e) = std::fs::write(&out, &csv) {
        eprintln!("write {} returned void: {}", out, e);
        std::process::exit(1);
    }
    eprintln!("d20 harvested {} station-days → {}", rows.len(), out);
    if ci_mode && !keep_local("data.pmel.noaa.gov", &out) {
        eprintln!("keep_local for {} returned void", out);
        std::process::exit(1);
    }
}
