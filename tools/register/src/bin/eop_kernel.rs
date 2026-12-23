use std::fs;

const COL_MJD: usize = 4;
const COL_XP: usize = 5;
const COL_YP: usize = 6;
const COL_UT1_UTC: usize = 7;
const COL_DX: usize = 8;
const COL_DY: usize = 9;
const COL_LOD: usize = 12;

#[derive(Clone, Copy)]
struct Row {
    mjd: f64,
    ut1: f64,
    xp: f64,
    yp: f64,
    lod: f64,
    dx: f64,
    dy: f64,
}

#[derive(Clone, Copy)]
struct BulletinRow {
    mjd: f64,
    ut1: f64,
    xp: f64,
    yp: f64,
    lod: Option<f64>,
    dx: f64,
    dy: f64,
    is_final: bool,
}

struct ExtensionHeader<'a> {
    source: &'a str,
    sha256: &'a str,
    start_mjd: f64,
    end_mjd: f64,
    last_final_mjd: Option<f64>,
}

fn header(
    source: &str,
    source_sha256: &str,
    rows: &[Row],
    extension: Option<&ExtensionHeader>,
) -> Option<String> {
    let first = rows.first()?.mjd;
    let last = rows.last()?.mjd;
    let label = if extension.is_some() {
        "# EOP (IERS C04, ITRF2020 + IERS Bulletin A extension) — mjd, UT1-UTC s, x_p arcsec, y_p arcsec, LOD s, dX arcsec, dY arcsec"
    } else {
        "# EOP (IERS C04, ITRF2020) — mjd, UT1-UTC s, x_p arcsec, y_p arcsec, LOD s, dX arcsec, dY arcsec"
    };
    let mut out = format!(
        "{label}\n\
         # source: {source}\n\
         # source-sha256: {source_sha256}\n"
    );
    if let Some(ext) = extension {
        out.push_str(&format!(
            "# extension-source: {}\n\
             # extension-source-sha256: {}\n",
            ext.source, ext.sha256
        ));
        if let Some(mjd) = ext.last_final_mjd {
            out.push_str(&format!(
                "# extension: MJD {:.0}..{:.0} from Bulletin A (I=final through {mjd:.0}, P=prediction after); LOD derived from -d(UT1-UTC)/dt where Bulletin A omits it; dX/dY Bulletin A mas -> arcsec\n",
                ext.start_mjd, ext.end_mjd
            ));
        } else {
            out.push_str(&format!(
                "# extension: MJD {:.0}..{:.0} from Bulletin A; LOD derived from -d(UT1-UTC)/dt where Bulletin A omits it; dX/dY Bulletin A mas -> arcsec\n",
                ext.start_mjd, ext.end_mjd
            ));
        }
    }
    out.push_str(&format!(
        "# layout: tokens 0-based YR MM DD HH MJD x y UT1-UTC dX dY xrt yrt LOD — dX=8, dY=9, LOD=12\n\
         # rows: {} — MJD {first:.0}..{last:.0}\n",
        rows.len()
    ));
    Some(out)
}

fn parse_flag_number(token: &str) -> Option<f64> {
    token
        .strip_prefix('I')
        .or_else(|| token.strip_prefix('P'))
        .unwrap_or(token)
        .parse::<f64>()
        .ok()
}

fn parse_bulletin_row(line: &str) -> Option<BulletinRow> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let mjd_idx = tokens.iter().position(|token| {
        token
            .strip_suffix(".00")
            .and_then(|v| v.parse::<f64>().ok())
            .is_some_and(|v| v > 30_000.0)
    })?;
    let mjd = tokens[mjd_idx].strip_suffix(".00")?.parse::<f64>().ok()?;
    let get = |offset: usize| tokens.get(mjd_idx + offset).copied();
    let flag = get(1)?;
    if !matches!(flag, "I" | "P") {
        return None;
    }
    let xp = get(2)?.parse::<f64>().ok()?;
    let yp = get(4)?.parse::<f64>().ok()?;
    let ut1 = parse_flag_number(get(6)?)?;
    let at = mjd_idx + 8;
    let (lod, next) = if matches!(tokens.get(at).copied(), Some("I" | "P")) {
        (None, at)
    } else {
        (Some(tokens.get(at)?.parse::<f64>().ok()? / 1000.0), at + 2)
    };
    let flag2 = tokens.get(next)?;
    if !matches!(*flag2, "I" | "P") {
        return None;
    }
    let dx = tokens.get(next + 1)?.parse::<f64>().ok()? / 1000.0;
    let dy = tokens.get(next + 3)?.parse::<f64>().ok()? / 1000.0;
    Some(BulletinRow {
        mjd,
        ut1,
        xp,
        yp,
        lod,
        dx,
        dy,
        is_final: flag == "I",
    })
}

fn parse_bulletin(text: &str) -> Vec<BulletinRow> {
    let mut rows: Vec<BulletinRow> = text
        .lines()
        .filter_map(parse_bulletin_row)
        .filter(|row| {
            [row.mjd, row.ut1, row.xp, row.yp, row.dx, row.dy]
                .iter()
                .all(|v| v.is_finite())
        })
        .collect();
    rows.sort_by(|a, b| a.mjd.total_cmp(&b.mjd));
    rows
}

fn bulletin_at(rows: &[BulletinRow], mjd: f64) -> Option<BulletinRow> {
    rows.binary_search_by(|row| row.mjd.total_cmp(&mjd))
        .ok()
        .map(|idx| rows[idx])
}

fn extend_with_bulletin(
    mut rows: Vec<Row>,
    bulletin: &[BulletinRow],
    end_mjd: f64,
) -> Option<Vec<Row>> {
    let last_c04 = rows.last()?.mjd;
    if end_mjd <= last_c04 {
        return None;
    }
    rows.sort_by(|a, b| a.mjd.total_cmp(&b.mjd));
    let mut extension: Vec<Row> = Vec::new();
    for br in bulletin {
        if br.mjd <= last_c04 || br.mjd > end_mjd {
            continue;
        }
        let lod = if let Some(lod) = br.lod {
            lod
        } else {
            let prev_ut1 = bulletin_at(bulletin, br.mjd - 1.0)
                .map(|b| b.ut1)
                .or_else(|| {
                    if (br.mjd - 1.0 - last_c04).abs() < 0.5 {
                        rows.last().map(|r| r.ut1)
                    } else {
                        None
                    }
                })?;
            match bulletin_at(bulletin, br.mjd + 1.0).map(|b| b.ut1) {
                Some(next_ut1) => -(next_ut1 - prev_ut1) / 2.0,
                None => -(br.ut1 - prev_ut1),
            }
        };
        extension.push(Row {
            mjd: br.mjd,
            ut1: br.ut1,
            xp: br.xp,
            yp: br.yp,
            lod,
            dx: br.dx,
            dy: br.dy,
        });
    }
    if extension.is_empty() {
        return None;
    }
    rows.extend(extension);
    Some(rows)
}

fn parse_c04(text: &str) -> (Vec<Row>, usize) {
    let mut rows: Vec<Row> = Vec::new();
    let mut skipped = 0usize;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let c: Vec<&str> = t.split_whitespace().collect();
        if c.len() <= COL_LOD {
            skipped += 1;
            continue;
        }
        let (Ok(mjd), Ok(xp), Ok(yp), Ok(ut1), Ok(dx), Ok(dy), Ok(lod)) = (
            c[COL_MJD].parse::<f64>(),
            c[COL_XP].parse::<f64>(),
            c[COL_YP].parse::<f64>(),
            c[COL_UT1_UTC].parse::<f64>(),
            c[COL_DX].parse::<f64>(),
            c[COL_DY].parse::<f64>(),
            c[COL_LOD].parse::<f64>(),
        ) else {
            skipped += 1;
            continue;
        };
        if ![mjd, xp, yp, ut1, dx, dy, lod]
            .iter()
            .all(|v| v.is_finite())
        {
            skipped += 1;
            continue;
        }
        rows.push(Row {
            mjd,
            ut1,
            xp,
            yp,
            lod,
            dx,
            dy,
        });
    }
    rows.sort_by(|a, b| a.mjd.total_cmp(&b.mjd));
    (rows, skipped)
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(out), Some(source), Some(source_sha256)) = (
        arg_value(&args, "--input"),
        arg_value(&args, "--emit-tsv"),
        arg_value(&args, "--source"),
        arg_value(&args, "--source-sha256"),
    ) else {
        eprintln!(
            "usage: eop_kernel --input <eopc04.txt> --source <product/url> --source-sha256 <hex> --emit-tsv <eop.tsv> [--bulletin-a <finals2000A.all> --bulletin-source <url> --bulletin-sha256 <hex> --bulletin-end-mjd <mjd>]"
        );
        std::process::exit(2);
    };
    let text = match fs::read_to_string(&input) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{input} unreadable — the EOP series stays unread ({e})");
            std::process::exit(1);
        }
    };
    let (mut rows, skipped) = parse_c04(&text);
    if rows.is_empty() {
        eprintln!("{input} carries no complete EOP row — nothing written");
        std::process::exit(1);
    }
    let bulletin_input = arg_value(&args, "--bulletin-a");
    let mut extension_meta: Option<(String, String, f64, f64, Option<f64>)> = None;
    if let Some(path) = bulletin_input {
        let (Some(bulletin_source), Some(bulletin_sha256), Some(end_mjd)) = (
            arg_value(&args, "--bulletin-source"),
            arg_value(&args, "--bulletin-sha256"),
            arg_value(&args, "--bulletin-end-mjd").and_then(|v| v.parse::<f64>().ok()),
        ) else {
            eprintln!(
                "--bulletin-a requires --bulletin-source, --bulletin-sha256 and --bulletin-end-mjd"
            );
            std::process::exit(2);
        };
        let bulletin_text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{path} unreadable — the Bulletin A extension stays unread ({e})");
                std::process::exit(1);
            }
        };
        let bulletin_rows = parse_bulletin(&bulletin_text);
        if bulletin_rows.is_empty() {
            eprintln!("{path} carries no complete Bulletin A row — nothing written");
            std::process::exit(1);
        }
        let last_c04 = rows[rows.len() - 1].mjd;
        let Some(extended) = extend_with_bulletin(rows.clone(), &bulletin_rows, end_mjd) else {
            eprintln!("Bulletin A adds no row beyond C04 MJD {last_c04:.0} up to {end_mjd:.0}");
            std::process::exit(1);
        };
        let start_mjd = last_c04 + 1.0;
        let actual_end_mjd = extended[extended.len() - 1].mjd;
        let last_final_mjd = bulletin_rows
            .iter()
            .filter(|r| r.is_final && r.mjd <= actual_end_mjd)
            .map(|r| r.mjd)
            .max_by(|a, b| a.total_cmp(b));
        rows = extended;
        extension_meta = Some((
            bulletin_source,
            bulletin_sha256,
            start_mjd,
            actual_end_mjd,
            last_final_mjd,
        ));
    }
    let extension_header = extension_meta
        .as_ref()
        .map(|(source, sha, start, end, last_final)| ExtensionHeader {
            source,
            sha256: sha,
            start_mjd: *start,
            end_mjd: *end,
            last_final_mjd: *last_final,
        });
    let Some(mut out_text) = header(&source, &source_sha256, &rows, extension_header.as_ref())
    else {
        eprintln!("{input} carries no complete EOP row — nothing written");
        std::process::exit(1);
    };
    for r in &rows {
        out_text.push_str(&format!(
            "{:.0}\t{:.7}\t{:.4}\t{:.4}\t{:.7}\t{:.6}\t{:.6}\n",
            r.mjd, r.ut1, r.xp, r.yp, r.lod, r.dx, r.dy
        ));
    }
    if let Err(e) = fs::write(&out, out_text) {
        eprintln!("{out} not written ({e})");
        std::process::exit(1);
    }
    println!(
        "eop: {} rows, {} skipped, MJD {:.0}..{:.0} -> {out}",
        rows.len(),
        skipped,
        rows[0].mjd,
        rows[rows.len() - 1].mjd
    );
}

#[cfg(test)]
mod tests {
    use super::{
        BulletinRow, ExtensionHeader, Row, extend_with_bulletin, header, parse_bulletin_row,
    };

    #[test]
    fn the_header_names_source_layout_and_range() {
        let rows = [
            Row {
                mjd: 37665.0,
                ut1: 0.0,
                xp: 0.0,
                yp: 0.0,
                lod: 0.0,
                dx: 0.0,
                dy: 0.0,
            },
            Row {
                mjd: 61256.0,
                ut1: 0.0,
                xp: 0.0,
                yp: 0.0,
                lod: 0.0,
                dx: 0.0,
                dy: 0.0,
            },
        ];
        let h = header("eopc04", "abc", &rows, None).expect("two rows");
        assert!(h.contains("# source: eopc04"), "{h}");
        assert!(h.contains("# source-sha256: abc"), "{h}");
        assert!(h.contains("dX=8, dY=9, LOD=12"), "{h}");
        assert!(h.contains("# rows: 2 — MJD 37665..61256"), "{h}");
        assert!(header("x", "y", &[], None).is_none());
    }

    #[test]
    fn the_header_names_the_bulletin_extension() {
        let rows = [Row {
            mjd: 61367.0,
            ut1: 0.0,
            xp: 0.0,
            yp: 0.0,
            lod: 0.0,
            dx: 0.0,
            dy: 0.0,
        }];
        let ext = ExtensionHeader {
            source: "finals2000A.all",
            sha256: "def",
            start_mjd: 61367.0,
            end_mjd: 61410.0,
            last_final_mjd: Some(61391.0),
        };
        let h = header("eopc04", "abc", &rows, Some(&ext)).expect("row");
        assert!(h.contains("# extension-source: finals2000A.all"), "{h}");
        assert!(h.contains("# extension-source-sha256: def"), "{h}");
        assert!(
            h.contains("I=final through 61391, P=prediction after"),
            "{h}"
        );
        assert!(h.contains("MJD 61367..61410"), "{h}");
    }

    #[test]
    fn the_bulletin_parser_reads_final_lod_and_prediction_rows() {
        let final_with_lod = "261123 61367.00 I  0.113551 0.000026  0.333407 0.000027  I-0.0816770 0.0000135  1.4210 0.0074  I     0.400    0.046    -0.099    0.034";
        let row = parse_bulletin_row(final_with_lod).expect("final row");
        assert!(row.is_final);
        assert!((row.mjd - 61367.0).abs() < 1e-9);
        assert!((row.ut1 - (-0.0816770)).abs() < 1e-9);
        assert!((row.lod.expect("lod") - 0.001421).abs() < 1e-9);
        assert!((row.dx - 0.000400).abs() < 1e-9);

        let prediction = "261218 61392.00 P  0.087479 0.000600  0.346245 0.000400  P-0.1079820 0.0000279                 P     0.427    0.128     0.076    0.160";
        let row = parse_bulletin_row(prediction).expect("prediction row");
        assert!(!row.is_final && row.lod.is_none());
        assert!((row.ut1 - (-0.1079820)).abs() < 1e-9);
        assert!((row.dx - 0.000427).abs() < 1e-9);
        assert!((row.dy - 0.000076).abs() < 1e-9);
    }

    #[test]
    fn the_extension_derives_missing_lod_from_ut1_differences() {
        let c04 = vec![Row {
            mjd: 100.0,
            ut1: 0.000,
            xp: 0.0,
            yp: 0.0,
            lod: 0.001,
            dx: 0.0,
            dy: 0.0,
        }];
        let bulletin = vec![
            BulletinRow {
                mjd: 101.0,
                ut1: 0.002,
                xp: 1.0,
                yp: 2.0,
                lod: Some(0.002),
                dx: 0.1,
                dy: 0.2,
                is_final: true,
            },
            BulletinRow {
                mjd: 102.0,
                ut1: 0.004,
                xp: 1.0,
                yp: 2.0,
                lod: None,
                dx: 0.1,
                dy: 0.2,
                is_final: false,
            },
            BulletinRow {
                mjd: 103.0,
                ut1: 0.007,
                xp: 1.0,
                yp: 2.0,
                lod: None,
                dx: 0.1,
                dy: 0.2,
                is_final: false,
            },
        ];
        let merged = extend_with_bulletin(c04, &bulletin, 102.0).expect("merged rows");
        assert_eq!(merged.len(), 3);
        assert!((merged[2].mjd - 102.0).abs() < 1e-9);
        assert!((merged[2].lod - (-(0.007 - 0.002) / 2.0)).abs() < 1e-12);
    }
}
