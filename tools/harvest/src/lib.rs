pub mod table;

use omegaflow::archivar::{BodyEphemeris, ExactKernelPaths};

pub fn load_exact_body_ephemeris(
    program: &str,
    args: &[String],
    body: &str,
) -> Result<BodyEphemeris, String> {
    let mut sources: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--ephemeris" {
            let value = args
                .get(i + 1)
                .ok_or_else(|| format!("{program}: --ephemeris carries no path or URL"))?;
            if !value.is_empty() {
                sources.push(value.clone());
            }
            i += 1;
        }
        i += 1;
    }
    if sources.is_empty() {
        return Err(format!(
            "{program}: --ephemeris <EPHS .slice | raw SPK> not supplied for body '{body}' — a fitted binary is rejected"
        ));
    }
    let kernels = ExactKernelPaths::from_args(args);
    if sources.len() == 1 && sources[0].starts_with("http") {
        let src = &sources[0];
        let bytes = omegaflow::archivar::fetch_raw_bytes(src)
            .ok_or_else(|| format!("{program}: ephemeris fetch void ({src})"))?;
        return omegaflow::archivar::parse_exact_ephemeris_bytes_with(&bytes, body, &kernels, src);
    }
    if sources.iter().any(|s| s.starts_with("http")) {
        return Err(format!(
            "{program}: --ephemeris mixes URL and local paths — pass local paths together or one URL"
        ));
    }
    omegaflow::archivar::load_exact_ephemeris_paths(&sources, body, &kernels)
}

pub fn reject_fitted_ephemeris(
    program: &str,
    bytes: &[u8],
) -> omegaflow::archivar::motion::BodyEphemeris {
    let kind = if bytes.starts_with(b"EPHS") {
        "EPHS slice (no body orientation/properties)"
    } else if bytes.starts_with(&[0xCF, 0x86]) {
        "legacy fitted CF-86 ephemeris binary"
    } else {
        "unrecognized ephemeris binary"
    };
    eprintln!(
        "{program}: {kind} rejected — fitted ephemerides are retired; a raw SPK+PCK station-frame path is unbuilt"
    );
    std::process::exit(2);
}
