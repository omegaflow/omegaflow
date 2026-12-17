use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use crate::archivar::{date_str, hour_str, load_env, sha256};

const R2_REGION: &str = "auto";
const R2_MIRROR_MAX_BYTES: u64 = 16 * 1024 * 1024;

pub const GITHUB_RELEASE_ASSET_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub const CDN_PART_MAX_BYTES: u64 = GITHUB_RELEASE_ASSET_MAX_BYTES - 1024 * 1024;

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub struct PartsManifest {
    pub total_sha256: String,
    pub parts: Vec<(String, String, u64)>,
}

pub fn parts_manifest_name(asset: &str) -> String {
    format!("{asset}.parts")
}

pub fn part_name(asset: &str, idx: usize) -> String {
    format!("{asset}.p{idx:03}")
}

pub fn format_parts_manifest(total_sha256: &str, parts: &[(String, String, u64)]) -> String {
    let mut s = String::new();
    s.push_str(&format!("parts {}\n", parts.len()));
    s.push_str(&format!("sha256 {}\n", total_sha256));
    for (name, sha, len) in parts {
        s.push_str(&format!("{} {} {}\n", name, sha, len));
    }
    s
}

pub fn parse_parts_manifest(text: &str) -> Option<PartsManifest> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let n: usize = lines.next()?.strip_prefix("parts ")?.trim().parse().ok()?;
    let total = lines.next()?.strip_prefix("sha256 ")?.trim().to_string();
    if !is_sha256_hex(&total) {
        return None;
    }
    let mut parts = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() != 3 {
            return None;
        }
        let sha = f[1].to_string();
        if !is_sha256_hex(&sha) {
            return None;
        }
        let len: u64 = f[2].parse().ok()?;
        parts.push((f[0].to_string(), sha, len));
    }
    if parts.len() != n {
        return None;
    }
    Some(PartsManifest {
        total_sha256: total,
        parts,
    })
}

fn r2_mirror_cap() -> u64 {
    std::env::var("OMEGAFLOW_R2_MIRROR_MAX_BYTES")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(R2_MIRROR_MAX_BYTES)
}

fn r2_mirror_within_cap(size: u64) -> bool {
    size <= r2_mirror_cap()
}

pub const EPHEMERIS_TAG: &str = "ssd.jpl.nasa.gov-ephemeris";
pub const CAPPED_RELEASE: &str = "ssd.jpl.nasa.gov";
pub const CDN_REPO: &str = "local";
pub const CDN_BASE: &str = "local";
pub const PS1_SLAB_BANDS: u32 = 80;
pub const MODIS_LST_CMG_FAMILY: &str = "data.lpdaac.earthdatacloud.nasa.gov-modis_lst_cmg";

pub fn ps1_slab_tag(proj: u32) -> String {
    format!("ps1-dr2-{}", (proj / PS1_SLAB_BANDS) * PS1_SLAB_BANDS)
}

pub fn modis_lst_cmg_tag_of(name: &str) -> Option<String> {
    let rest = name.strip_prefix("modis_lst_cmg_")?;
    let (product, tail) = rest.split_once('_')?;
    if product.is_empty() {
        return None;
    }
    let year = modis_lst_cmg_year(tail)?;
    Some(format!("{MODIS_LST_CMG_FAMILY}-{product}-{year}"))
}

fn modis_lst_cmg_year(tail: &str) -> Option<&str> {
    if let Some(y) = tail.strip_suffix(".manifest") {
        return ascii_year(y);
    }
    let granule = tail.strip_suffix(".bin")?;
    let a = granule.find(".A")?;
    ascii_year(granule.get(a + 2..)?)
}

fn ascii_year(s: &str) -> Option<&str> {
    let y = s.get(0..4)?;
    if y.bytes().all(|b| b.is_ascii_digit()) {
        Some(y)
    } else {
        None
    }
}

pub fn cdn_base() -> String {
    if let Ok(base) = std::env::var("OMEGAFLOW_CDN_BASE") {
        return base;
    }
    CDN_BASE.to_string()
}

static VERIFIED_RELEASES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn verified_releases() -> &'static Mutex<HashSet<String>> {
    VERIFIED_RELEASES.get_or_init(|| Mutex::new(HashSet::new()))
}

fn release_verified(tag: &str) -> bool {
    verified_releases()
        .lock()
        .map(|set| set.contains(tag))
        .unwrap_or(false)
}

fn mark_release_verified(tag: &str) {
    if let Ok(mut set) = verified_releases().lock() {
        set.insert(tag.to_string());
    }
}

fn netloc_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    rest.split(['/', '?']).next().filter(|s| !s.is_empty())
}

fn normalize_tag(tag: &str) -> &str {
    tag.strip_prefix("www.").unwrap_or(tag)
}

fn cdn_tag_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix(CDN_BASE)?.strip_prefix('/')?;
    rest.split('/').next().filter(|s| !s.is_empty())
}

fn admitted_terms(token: &str) -> bool {
    let t = token.trim().to_ascii_lowercase();
    if t.is_empty() {
        return false;
    }
    licences()
        .iter()
        .any(|(term, verdict)| *term == t && *verdict == "admitted")
}

fn licences() -> &'static [(String, String)] {
    static LIST: OnceLock<Vec<(String, String)>> = OnceLock::new();
    LIST.get_or_init(|| {
        include_str!("licences.tsv")
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let term = parts.next()?.trim().to_ascii_lowercase();
                let verdict = parts.next()?.trim().to_ascii_lowercase();
                if term == "term" || term.is_empty() || verdict.is_empty() {
                    return None;
                }
                Some((term, verdict))
            })
            .collect()
    })
}

fn registered_netlocs() -> &'static HashSet<String> {
    static SET: OnceLock<HashSet<String>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut set = HashSet::new();
        for path in ["phi/measurements.φ", "phi/ephemerides.φ"] {
            if let Ok(text) = std::fs::read_to_string(path) {
                collect_registered_netlocs(&text, &mut set);
            }
        }
        if let Ok(text) = std::fs::read_to_string("phi/delivery.φ") {
            collect_delivery_netlocs(&text, &mut set);
        }
        set
    })
}

fn collect_delivery_netlocs(text: &str, set: &mut HashSet<String>) {
    let mut tag: Option<String> = None;
    let mut admitted = false;
    let flush = |tag: &mut Option<String>, admitted: bool, set: &mut HashSet<String>| {
        if admitted {
            if let Some(t) = tag.take() {
                set.insert(t);
            }
        } else {
            *tag = None;
        }
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut tag, admitted, set);
            admitted = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("Dataset ") {
            let first = netloc_of(rest).or_else(|| rest.split('/').next());
            tag = first
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| normalize_tag(s).to_string());
        } else if let Some(rest) = line.trim_start().strip_prefix("license ") {
            admitted = admitted_terms(rest.split_whitespace().next().unwrap_or(""));
        }
    }
    flush(&mut tag, admitted, set);
}

fn collect_registered_netlocs(text: &str, set: &mut HashSet<String>) {
    let mut netlocs: Vec<String> = Vec::new();
    let mut admitted = false;
    let flush = |netlocs: &mut Vec<String>, admitted: bool, set: &mut HashSet<String>| {
        if admitted {
            for n in netlocs.drain(..) {
                set.insert(n);
            }
        } else {
            netlocs.clear();
        }
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut netlocs, admitted, set);
            admitted = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("url ") {
            if let Some(k) = cdn_tag_of(rest).or_else(|| netloc_of(rest)) {
                netlocs.push(normalize_tag(k).to_string());
            }
        } else if let Some(rest) = line.strip_prefix("origin ") {
            if let Some(nl) = netloc_of(rest) {
                netlocs.push(normalize_tag(nl).to_string());
            }
        } else if let Some(rest) = line.strip_prefix("terms ") {
            admitted = admitted_terms(rest.split_whitespace().next().unwrap_or(""));
        }
    }
    flush(&mut netlocs, admitted, set);
}

pub fn print_block(tag: &str, asset: &str, origin: &str, format: &str, compiler: &str) {
    let name = std::path::Path::new(asset)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(asset);
    println!("url local/{tag}/{name}");
    println!("format {format}");
    println!("origin {origin}");
    println!("compiler {compiler}");
    if let Ok(bytes) = std::fs::read(asset) {
        println!("sha256 {}", sha256::sha256_hex(&bytes));
    }
}

pub fn require_ci() {}

pub fn tag_is_admitted(tag: &str) -> bool {
    let t = normalize_tag(tag);
    let registered = registered_netlocs();
    if registered.contains(t) {
        return true;
    }
    registered.iter().any(|source| {
        t.len() > source.len()
            && t.starts_with(source.as_str())
            && t.as_bytes()[source.len()] == b'-'
    })
}

pub fn body_mean_radius_km(name: &str) -> Result<f64, String> {
    let props = body_props(name)?;
    crate::archivar::motion::mean_radius_m(&props)
        .map(|m| m / 1000.0)
        .ok_or_else(|| format!("{name} body properties carry no radii"))
}

pub fn body_ellipsoid(name: &str) -> Result<(f64, f64), String> {
    let props = body_props(name)?;
    let a = props.radius_m;
    let b = props.radii_b.unwrap_or(a);
    let f = match props.flattening {
        Some(v) => v,
        None => (a - b) / a,
    };
    if a.is_finite() && a > 0.0 && f.is_finite() && (0.0..1.0).contains(&f) {
        Ok((a, f))
    } else {
        Err(format!("{name} body properties carry no usable ellipsoid"))
    }
}

pub fn body_ephemeris(name: &str) -> Result<crate::archivar::BodyEphemeris, String> {
    let url = body_url(name);
    let bytes = crate::archivar::fetch_raw_bytes(&url)
        .ok_or_else(|| format!("{name} ephemeris fetch void ({url})"))?;
    crate::archivar::parse_ephemeris_binary(&bytes)
        .ok_or_else(|| format!("{name} ephemeris binary unread ({url})"))
}

pub fn body_props(name: &str) -> Result<crate::archivar::motion::BodyProperties, String> {
    let eph = body_ephemeris(name)?;
    eph.props
        .ok_or_else(|| format!("{name} ephemeris carries no body properties"))
}

fn cdn_writes_frozen() -> bool {
    true
}

pub fn keep_local(_tag: &str, _path: &str) -> bool {
    true
}

pub fn r2_mirror(_tag: &str, _path: &str) -> bool {
    false
}

pub fn body_url(name: &str) -> String {
    format!("{}/{}/ephemeris_{}.bin", CDN_BASE, EPHEMERIS_TAG, name)
}

pub fn delete_release_asset(_tag: &str, _name: &str) -> bool {
    false
}

pub fn release_asset_sha256(tag: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if std::env::var("GH_TOKEN").is_err() {
        return map;
    }
    let out = Command::new("gh")
        .arg("release")
        .arg("view")
        .arg(tag)
        .arg("--repo")
        .arg(CDN_REPO)
        .arg("--json")
        .arg("assets")
        .arg("--jq")
        .arg(".assets[] | \"\\(.name) \\(.digest)\"")
        .output();
    let Ok(o) = out else {
        return map;
    };
    if !o.status.success() {
        return map;
    }
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let mut it = line.split_whitespace();
        let (Some(name), Some(digest)) = (it.next(), it.next()) else {
            continue;
        };
        if let Some(hex) = digest.strip_prefix("sha256:") {
            let hexpub fn release_asset_sha256(_tag: &str) -> HashMap<String, String> {
    HashMap::new()
}

pub fn ensure_release(_tag: &str) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_a_judged_licence() {
        let bad: Vec<(&str, &str)> = licences()
            .iter()
            .filter(|(_, verdict)| verdict.as_str() != "admitted" && verdict.as_str() != "declined")
            .map(|(term, verdict)| (term.as_str(), verdict.as_str()))
            .collect();
        assert!(
            bad.is_empty(),
            "a licence row is either admitted or declined — no third state: {bad:?}"
        );
    }

    #[test]
    fn an_unjudged_terms_token_is_not_admitted() {
        let Ok(text) = std::fs::read_to_string("phi/measurements.φ") else {
            return;
        };
        let mut tokens: Vec<String> = text
            .lines()
            .filter_map(|line| line.strip_prefix("terms "))
            .filter_map(|rest| rest.split_whitespace().next())
            .map(|token| token.to_ascii_lowercase())
            .collect();
        tokens.sort();
        tokens.dedup();
        let unjudged: Vec<&str> = tokens
            .iter()
            .map(String::as_str)
            .filter(|token| !licences().iter().any(|(term, _)| term.as_str() == *token))
            .collect();
        for token in &unjudged {
            assert!(
                !admitted_terms(token),
                "{token} is not judged and must not be admitted"
            );
        }
    }

    #[test]
    fn every_verdict_carries_its_reason() {
        let offenders: Vec<&str> = licences()
            .iter()
            .map(|(term, _)| term.as_str())
            .filter(|term| licences_note(term).unwrap_or("").trim().is_empty())
            .collect();
        assert!(
            offenders.is_empty(),
            "tokens without a reason in the licence list: {offenders:?}"
        );
    }

    fn licences_note(term: &str) -> Option<&'static str> {
        static NOTES: OnceLock<Vec<(String, String)>> = OnceLock::new();
        let notes = NOTES.get_or_init(|| {
            include_str!("licences.tsv")
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .filter_map(|line| {
                    let mut parts = line.split('\t');
                    let term = parts.next()?.trim().to_ascii_lowercase();
                    let _verdict = parts.next()?;
                    let note = parts.next().unwrap_or("").to_string();
                    Some((term, note))
                })
                .collect()
        });
        notes
            .iter()
            .find(|(t, _)| t == term)
            .map(|(_, note)| note.as_str())
    }

    #[test]
    fn r2_mirror_is_off_unless_the_flag_is_set() {
        if std::env::var("OMEGAFLOW_R2_MIRROR").is_ok() {
            return;
        }
        assert!(!r2_mirror("ci-probe", "Cargo.toml"));
    }

    #[test]
    fn r2_mirror_cap_excludes_dataset_scale_assets() {
        if std::env::var("OMEGAFLOW_R2_MIRROR_MAX_BYTES").is_ok() {
            return;
        }
        assert!(r2_mirror_within_cap(1024));
        assert!(r2_mirror_within_cap(R2_MIRROR_MAX_BYTES));
        assert!(!r2_mirror_within_cap(R2_MIRROR_MAX_BYTES + 1));
        assert!(!r2_mirror_within_cap(100 * 1024 * 1024));
    }

    #[test]
    fn netloc_matches_the_release_tag_after_www_strip() {
        assert_eq!(
            netloc_of("https://www.geoazur.fr/astrogeo/x"),
            Some("www.geoazur.fr")
        );
        assert_eq!(
            netloc_of("http://jvo.nao.ac.jp/skynode/do/x"),
            Some("jvo.nao.ac.jp")
        );
        assert_eq!(normalize_tag("www.geoazur.fr"), "geoazur.fr");
        assert_eq!(normalize_tag("jvo.nao.ac.jp"), "jvo.nao.ac.jp");
        assert_eq!(
            cdn_tag_of(
                "local/ser.im-ldi.com/x.bin"
            ),
            Some("ser.im-ldi.com")
        );
        assert_eq!(cdn_tag_of("https://api.open-meteo.com/v1/forecast"), None);
        assert_eq!(netloc_of("procedure: SPK/DAF harvest"), None);
    }

    #[test]
    fn parts_manifest_round_trips() {
        let parts = vec![
            (part_name("big.tif", 0), "a".repeat(64), CDN_PART_MAX_BYTES),
            (part_name("big.tif", 1), "b".repeat(64), 1234),
        ];
        let text = format_parts_manifest(&"c".repeat(64), &parts);
        let parsed = parse_parts_manifest(&text).expect("round trip");
        assert_eq!(parsed.total_sha256, "c".repeat(64));
        assert_eq!(parsed.parts, parts);
        assert_eq!(parts_manifest_name("big.tif"), "big.tif.parts");
        assert_eq!(part_name("big.tif", 0), "big.tif.p000");
        assert_eq!(part_name("big.tif", 11), "big.tif.p011");
    }

    #[test]
    fn parts_manifest_rejects_a_count_mismatch() {
        let text = "parts 2\nsha256 ".to_string()
            + &"c".repeat(64)
            + "\nbig.tif.p000 "
            + &"a".repeat(64)
            + " 10\n";
        assert!(parse_parts_manifest(&text).is_none());
    }

    #[test]
    fn modis_lst_cmg_tag_parses_the_granule_shard() {
        assert_eq!(
            modis_lst_cmg_tag_of("modis_lst_cmg_8day_MOD11C2.A2000049.061.2020330085614.bin")
                .as_deref(),
            Some("data.lpdaac.earthdatacloud.nasa.gov-modis_lst_cmg-8day-2000")
        );
        assert_eq!(
            modis_lst_cmg_tag_of("modis_lst_cmg_monthly_MOD11C3.A2026348.061.2026182060603.bin")
                .as_deref(),
            Some("data.lpdaac.earthdatacloud.nasa.gov-modis_lst_cmg-monthly-2026")
        );
    }

    #[test]
    fn modis_lst_cmg_tag_parses_the_year_manifest() {
        assert_eq!(
            modis_lst_cmg_tag_of("modis_lst_cmg_8day_2000.manifest").as_deref(),
            Some("data.lpdaac.earthdatacloud.nasa.gov-modis_lst_cmg-8day-2000")
        );
        assert_eq!(
            modis_lst_cmg_tag_of("modis_lst_cmg_monthly_2026.manifest").as_deref(),
            Some("data.lpdaac.earthdatacloud.nasa.gov-modis_lst_cmg-monthly-2026")
        );
    }

    #[test]
    fn admitted_terms_is_an_allowlist() {
        assert!(admitted_terms("CC-BY-4.0"));
        assert!(admitted_terms("CC-BY-NC-4.0"));
        assert!(admitted_terms("CC-BY-SA-4.0"));
        assert!(admitted_terms("PD"));
        assert!(admitted_terms("PD-USGov"));
        assert!(admitted_terms("CC0-1.0"));
        assert!(admitted_terms("OGL-UK-3.0"));
        assert!(admitted_terms("etalab-2.0"));
        assert!(admitted_terms("jp-public-data-license-1.0"));
        assert!(admitted_terms("own-work"));
        assert!(!admitted_terms("free-open"));
        assert!(admitted_terms("vizier-scientific-free"));
        assert!(!admitted_terms("other-attribution"));
        assert!(admitted_terms("ODbL-1.0"));
        assert!(!admitted_terms("per-service-terms"));
        assert!(admitted_terms("MIT"));
        assert!(!admitted_terms("no-license-stated"));
        assert!(!admitted_terms("all-rights-reserved"));
        assert!(!admitted_terms("auth-required"));
        assert!(!admitted_terms("registration-required"));
        assert!(!admitted_terms("no-redistribution"));
        assert!(!admitted_terms("lasp-permission-required"));
        assert!(!admitted_terms(""));
    }

    #[test]
    fn a_tag_is_admitted_from_the_ephemerides_register() {
        let mut set = HashSet::new();
        let text = "url local/ftp.imcce.fr/ephemeris_inpop_earth.bin\nterms etalab-2.0 https://seop.obspm.fr/en/terms/\n\n";
        collect_registered_netlocs(text, &mut set);
        assert!(set.contains("ftp.imcce.fr"));
    }

    #[test]
    fn modis_lst_cmg_tag_returns_void_for_series_manifests_and_foreign_names() {
        assert_eq!(modis_lst_cmg_tag_of("modis_lst_cmg_8day.manifest"), None);
        assert_eq!(modis_lst_cmg_tag_of("modis_lst_cmg_monthly.manifest"), None);
        assert_eq!(modis_lst_cmg_tag_of("modis_lst_cmg_8day_garbage.bin"), None);
        assert_eq!(modis_lst_cmg_tag_of("modis_lst_cmg__2000.manifest"), None);
        assert_eq!(modis_lst_cmg_tag_of("ps1-dr2-0"), None);
        assert_eq!(modis_lst_cmg_tag_of(""), None);
    }
}
