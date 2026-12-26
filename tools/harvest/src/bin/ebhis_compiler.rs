use omegaflow::archivar::ebhis::{
    EbhisSeries, N_CHANNELS, parse_tsv as parse_bin, write_tsv as write_bin,
};
use omegaflow::archivar::fetch_raw_bytes;
use omegaflow::archivar::sha256::sha256_hex;
use omegaflow::cdn::keep_local;
use omegaflow::fits::{FitsHeader, FitsImage, FitsTable};

const NETLOC: &str = "cdsarc.cds.unistra.fr";
const FORMAT: &str = "ebhis_hpx_series";
const ASSET: &str = "ebhis_hpx190.tsv";
const DEFAULT_URL: &str = "https://cdsarc.cds.unistra.fr/ftp/J/A+A/585/A41/hpx/HPX_190.fit";
const DEFAULT_OUT: &str = "sources/cdsarc.cds.unistra.fr/ebhis_hpx190.tsv";

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn find_table(bytes: &[u8]) -> Option<FitsTable> {
    let mut off = 0usize;
    while off + 80 <= bytes.len() {
        let (hdr, _) = FitsHeader::parse(bytes, off)?;
        if hdr.value("XTENSION") == Some("'BINTABLE'") {
            let (table, next) = FitsTable::parse(bytes, off)?;
            if hdr.str_unescaped("EXTNAME").as_deref() == Some("EBHIS-HPX") {
                return Some(table);
            }
            if next <= off {
                return None;
            }
            off = next;
            continue;
        }
        let (_, next) = FitsImage::parse(bytes, off)?;
        if next <= off {
            return None;
        }
        off = next;
    }
    None
}

fn read_series(table: &FitsTable, bytes: &[u8]) -> Option<Vec<EbhisSeries>> {
    let hpx_col = table.column("HPXINDEX")?;
    let glon_col = table.column("GLON")?;
    let glat_col = table.column("GLAT")?;
    let data_col = table.column("DATA")?;
    let wdata_col = table.column("WDATA")?;
    let mut out = Vec::new();
    for row in 0..table.n_rows {
        let Some(hpx) = table.cell_i64(bytes, row, hpx_col) else {
            continue;
        };
        if hpx < 0 {
            continue;
        }
        let Some(glon) = table.cell_f64(bytes, row, glon_col) else {
            continue;
        };
        let Some(glat) = table.cell_f64(bytes, row, glat_col) else {
            continue;
        };
        if !glon.is_finite() || !glat.is_finite() {
            continue;
        }
        let Some(data) = table.cell_array_f64(bytes, row, data_col) else {
            continue;
        };
        let Some(wdata) = table.cell_array_f64(bytes, row, wdata_col) else {
            continue;
        };
        if data.len() != N_CHANNELS || wdata.len() != N_CHANNELS {
            continue;
        }
        let channels: Vec<Option<f64>> = (0..N_CHANNELS)
            .map(|c| {
                let d = data[c];
                let w = wdata[c];
                if d.is_finite() && w.is_finite() && w > 0.0 {
                    Some(d)
                } else {
                    None
                }
            })
            .collect();
        out.push(EbhisSeries {
            hpx_index: hpx as u64,
            glon,
            glat,
            channels,
        });
    }
    Some(out)
}

fn sample_channels() -> Vec<Option<f64>> {
    (0..N_CHANNELS)
        .map(|c| match c {
            0 => Some(-12.5),
            7 => Some(0.0),
            16 => Some(41.25),
            944 => Some(3.5),
            _ => None,
        })
        .collect()
}

fn run(args: &[String]) -> Result<(), String> {
    let ci_mode = args.iter().any(|a| a == "--ci-mode");
    let input = arg_value(args, "--input");
    let url = match arg_value(args, "--url") {
        Some(v) => v,
        None => DEFAULT_URL.to_string(),
    };
    let out = match arg_value(args, "--out") {
        Some(p) if !p.is_empty() => p,
        _ => DEFAULT_OUT.to_string(),
    };
    let bytes = match &input {
        Some(path) => std::fs::read(path).map_err(|e| format!("{path}: read void ({e})"))?,
        None => fetch_raw_bytes(&url)
            .ok_or_else(|| format!("{url}: fetch void — the asset stays unwritten"))?,
    };
    let table = find_table(&bytes).ok_or_else(|| {
        "the EBHIS-HPX BINTABLE stays unread — the asset stays unwritten".to_string()
    })?;
    let series = read_series(&table, &bytes).ok_or_else(|| {
        "the EBHIS-HPX columns stay unread — the asset stays unwritten".to_string()
    })?;
    if series.is_empty() {
        return Err(
            "no HPX pixel left the table — the asset stays unwritten (0 honored)".to_string(),
        );
    }
    let bin = write_bin(&series)
        .ok_or_else(|| "a held channel is not finite — the asset stays unwritten".to_string())?;
    match parse_bin(bin.as_bytes()) {
        Some(parsed) if parsed == series => {}
        _ => {
            return Err("the roundtrip does not read back — the asset stays unwritten".to_string());
        }
    }
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {} void: {e}", parent.display()))?;
        }
    }
    std::fs::write(&out, &bin).map_err(|e| format!("write {out} void: {e}"))?;

    let total_channels = series.len() * N_CHANNELS;
    let present: usize = series
        .iter()
        .map(|s| s.channels.iter().filter(|c| c.is_some()).count())
        .sum();
    let origin = match input {
        Some(path) => path,
        None => url,
    };
    println!("url local/{NETLOC}/{ASSET}");
    println!("origin {origin}");
    println!("compiler tools/harvest/src/bin/ebhis_compiler.rs");
    println!("format {FORMAT}");
    println!("sha256 {}", sha256_hex(bin.as_bytes()));
    eprintln!(
        "{out}: {} series, {}/{} channels present, {} B, roundtrip parses",
        series.len(),
        present,
        total_channels,
        bin.len()
    );
    if ci_mode && !keep_local(NETLOC, &out) {
        return Err(format!("{out}: the CDN upload returned void"));
    }
    Ok(())
}

fn selftest() {
    let series = vec![
        EbhisSeries {
            hpx_index: 1_000_003,
            glon: 122.25,
            glat: 15.5,
            channels: sample_channels(),
        },
        EbhisSeries {
            hpx_index: 1_000_004,
            glon: 122.75,
            glat: 15.0,
            channels: (0..N_CHANNELS).map(|_| None).collect(),
        },
    ];
    let Some(text) = write_bin(&series) else {
        eprintln!("selftest: write_tsv void");
        std::process::exit(1);
    };
    if parse_bin(text.as_bytes()) != Some(series.clone()) {
        eprintln!("selftest: the roundtrip does not read back");
        std::process::exit(1);
    }
    if parse_bin(text.as_bytes()[..text.len() - 1].as_ref()).is_some() {
        eprintln!("selftest: a truncated table reads back");
        std::process::exit(1);
    }
    eprintln!("ebhis_compiler: selftest passes (HPX pixel -> TSV channels)");
}

fn main() {
    omegaflow::archivar::cdn::require_ci();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--selftest") {
        selftest();
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!(
            "usage: ebhis_compiler [--url {DEFAULT_URL}] [--input <HPX_190.fit>] [--out <file.tsv>] [--ci-mode] | --selftest"
        );
        std::process::exit(2);
    }
    if let Err(msg) = run(&args) {
        eprintln!("ebhis_compiler: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_roundtrips_the_measured_channels() {
        let series = vec![EbhisSeries {
            hpx_index: 42,
            glon: 10.0,
            glat: -3.0,
            channels: sample_channels(),
        }];
        let text = write_bin(&series).expect("finite series encode");
        assert_eq!(parse_bin(text.as_bytes()), Some(series));
    }

    #[test]
    fn parse_tsv_refuses_a_truncated_table() {
        let series = vec![EbhisSeries {
            hpx_index: 7,
            glon: 1.0,
            glat: 2.0,
            channels: sample_channels(),
        }];
        let text = write_bin(&series).expect("finite series encode");
        assert_eq!(parse_bin(&text.as_bytes()[..text.len() - 1]), None);
    }

    #[test]
    fn write_tsv_refuses_a_mismatched_channel_count() {
        let series = vec![EbhisSeries {
            hpx_index: 7,
            glon: 1.0,
            glat: 2.0,
            channels: vec![Some(1.0)],
        }];
        assert_eq!(write_bin(&series), None);
    }
}
