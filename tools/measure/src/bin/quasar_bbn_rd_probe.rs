use std::env;
use std::process::exit;

const COOKE_DH_CENTRAL: f64 = 2.527e-5;
const COOKE_DH_SIGMA: f64 = 0.030e-5;
const COOKE_OMEGA_B_H2: f64 = 0.02235;
const COOKE_OMEGA_B_DH_PART: f64 = 0.00016;
const COOKE_OMEGA_B_BBN_PART: f64 = 0.00033;
const ETA10_PER_OMEGA_B: f64 = 273.78;
const ETA10_FACTOR_SIGMA: f64 = 0.18;

const EH_RD_CONSTANT: f64 = 55.154;
const EH_RD_NEUTRINO: f64 = 72.3;
const EH_RD_NEUTRINO_OFFSET: f64 = 0.0006;
const EH_RD_OMEGA_M_EXP: f64 = 0.25351;
const EH_RD_OMEGA_B_EXP: f64 = 0.12807;

const PLANCK_OMEGA_C_H2: f64 = 0.1200;
const PLANCK_OMEGA_NU_H2: f64 = 0.000644;
const CMB_RD_MPC: f64 = 147.0908;
const CMB_RD_SIGMA_MPC: f64 = 0.2653;
const CMB_H0: f64 = 67.3576;
const SH0ES_H0: f64 = 73.04;

struct Args {
    dh: f64,
    dh_sigma: f64,
    omega_c: f64,
    omega_nu: f64,
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn parse_number(args: &[String], flag: &str, default: f64) -> Result<f64, String> {
    match arg_value(args, flag) {
        Some(raw) => match raw.parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => Ok(v),
            _ => Err(format!(
                "{flag} requires a positive finite number, got {raw}"
            )),
        },
        None => Ok(default),
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: quasar_bbn_rd_probe [--d-h <value>] [--d-h-sigma <value>] [--omega-c <value>] [--omega-nu <value>]"
    );
    exit(2);
}

fn sound_horizon_eh98(omega_b: f64, omega_m: f64, omega_nu: f64) -> f64 {
    let nu_term = (omega_nu + EH_RD_NEUTRINO_OFFSET).powi(2);
    EH_RD_CONSTANT * (-EH_RD_NEUTRINO * nu_term).exp()
        / (omega_m.powf(EH_RD_OMEGA_M_EXP) * omega_b.powf(EH_RD_OMEGA_B_EXP))
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
    }
    let parsed = Args {
        dh: match parse_number(&args, "--d-h", COOKE_DH_CENTRAL) {
            Ok(v) => v,
            Err(msg) => {
                eprintln!("quasar_bbn_rd_probe: {msg}");
                exit(2);
            }
        },
        dh_sigma: match parse_number(&args, "--d-h-sigma", COOKE_DH_SIGMA) {
            Ok(v) => v,
            Err(msg) => {
                eprintln!("quasar_bbn_rd_probe: {msg}");
                exit(2);
            }
        },
        omega_c: match parse_number(&args, "--omega-c", PLANCK_OMEGA_C_H2) {
            Ok(v) => v,
            Err(msg) => {
                eprintln!("quasar_bbn_rd_probe: {msg}");
                exit(2);
            }
        },
        omega_nu: match parse_number(&args, "--omega-nu", PLANCK_OMEGA_NU_H2) {
            Ok(v) => v,
            Err(msg) => {
                eprintln!("quasar_bbn_rd_probe: {msg}");
                exit(2);
            }
        },
    };

    let slope_magnitude = COOKE_OMEGA_B_DH_PART / COOKE_DH_SIGMA;
    let omega_b = COOKE_OMEGA_B_H2 - slope_magnitude * (parsed.dh - COOKE_DH_CENTRAL);
    if !(omega_b.is_finite() && omega_b > 0.0) {
        eprintln!("quasar_bbn_rd_probe: D/H yields no positive Omega_b h^2 — unmeasured");
        exit(1);
    }
    let sigma_omega_b_dh = slope_magnitude * parsed.dh_sigma;
    let sigma_omega_b = sigma_omega_b_dh.hypot(COOKE_OMEGA_B_BBN_PART);

    let omega_m = omega_b + parsed.omega_c;
    let rd = sound_horizon_eh98(omega_b, omega_m, parsed.omega_nu);
    if !(rd.is_finite() && rd > 0.0) {
        eprintln!("quasar_bbn_rd_probe: sound horizon is not finite — unmeasured");
        exit(1);
    }
    let dln_rd_domega_b = EH_RD_OMEGA_M_EXP / omega_m + EH_RD_OMEGA_B_EXP / omega_b;
    let sigma_rd = rd * dln_rd_domega_b * sigma_omega_b;

    let eta10 = ETA10_PER_OMEGA_B * omega_b;
    let sigma_eta10 = (ETA10_PER_OMEGA_B * sigma_omega_b).hypot(ETA10_FACTOR_SIGMA * omega_b);

    let delta_rd = rd - CMB_RD_MPC;
    let combined_rd_sigma = sigma_rd.hypot(CMB_RD_SIGMA_MPC);
    let tension_sigma = delta_rd.abs() / combined_rd_sigma;
    let h0_bbn_root = CMB_H0 * CMB_RD_MPC / rd;
    let delta_h0 = h0_bbn_root - CMB_H0;
    let sigma_h0 = CMB_H0 * sigma_rd / rd;
    let ladder_gap = SH0ES_H0 - CMB_H0;
    let gap_fraction = 100.0 * sigma_h0 / ladder_gap;

    println!("quasar BBN D/H -> r_d probe");
    println!(
        "source D/H: Cooke, Pettini & Steidel 2018, ApJ 855, 102, DOI 10.3847/1538-4357/aaab53 (arXiv:1710.11129)"
    );
    println!(
        "input (D/H)_P = {:.4}e-5 +- {:.4}e-5 | log10 = {:.4} +- {:.4}",
        parsed.dh * 1e5,
        parsed.dh_sigma * 1e5,
        parsed.dh.log10(),
        (parsed.dh_sigma / (parsed.dh * std::f64::consts::LN_10))
    );
    println!(
        "BBN chain: Cooke et al. 2018 empirical D(p,gamma)3He rate: 100 Omega_b h^2 = 2.235 +- 0.016 (D/H) +- 0.033 (BBN) at D/H = 2.527e-5"
    );
    println!(
        "omega_b_h2 = {:.6} +- {:.6} (D/H part {:.6}, BBN calculation part {:.6})",
        omega_b, sigma_omega_b, sigma_omega_b_dh, COOKE_OMEGA_B_BBN_PART
    );
    println!("eta_10 = {eta10:.4} +- {sigma_eta10:.4}");
    println!(
        "cosmology assumptions (borrowed, not BBN): omega_c_h2 = {:.4}, omega_nu_h2 = {:.6} (Planck 2018 base-LCDM mean values)",
        parsed.omega_c, parsed.omega_nu
    );
    println!(
        "r_d (Eisenstein & Hu 1998 eq. 6) = {rd:.4} +- {sigma_rd:.4} Mpc (uncertainty from BBN omega_b only)"
    );
    println!(
        "CMB r_d (Planck 2018 R3.00 lensed baseline chain, register) = {CMB_RD_MPC:.4} +- {CMB_RD_SIGMA_MPC:.4} Mpc"
    );
    println!(
        "deviation r_d(BBN) - r_d(CMB) = {delta_rd:+.4} Mpc = {tension_sigma:.2} sigma (combined formal sigma {combined_rd_sigma:.4} Mpc)"
    );
    println!(
        "H0 scaling at fixed BAO geometry: H0(BBN r_d) = {h0_bbn_root:.4} km/s/Mpc, shift {delta_h0:+.4}, sigma {sigma_h0:.4} km/s/Mpc"
    );
    println!(
        "ladder gap (SH0ES {SH0ES_H0:.2} - Planck {CMB_H0:.4}) = {ladder_gap:.4} km/s/Mpc; BBN r_d sigma alone carries {gap_fraction:.1}% of the gap"
    );
}
