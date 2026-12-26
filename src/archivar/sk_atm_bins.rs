use crate::archivar::harvest_table::{self, Table};
use crate::archivar::inflate::{gunzip, tar_members};

const NAMES: [&str; 6] = ["bin", "logp_lo", "logp_hi", "cosz_lo", "cosz_hi", "count"];
const BININFO_SUFFIX: &str = "sk_2023_BinInfo.txt";
const DATA_SUFFIX: &str = "sk_2023_Data.txt";

fn parse_edges(text: &str) -> Vec<[f64; 4]> {
    let mut edges = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = t.split_whitespace().collect();
        if cells.len() < 5 {
            continue;
        }
        let at = cells.len() - 4;
        let parsed: Option<Vec<f64>> = cells[at..]
            .iter()
            .map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite()))
            .collect();
        let Some(values) = parsed else {
            continue;
        };
        let Some(edge) = values.get(0..4) else {
            continue;
        };
        edges.push([edge[0], edge[1], edge[2], edge[3]]);
    }
    edges
}

fn parse_counts(text: &str) -> Vec<f64> {
    let mut counts = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let Some(token) = t.split_whitespace().next() else {
            continue;
        };
        if let Ok(value) = token.parse::<f64>() {
            if value.is_finite() && value >= 0.0 {
                counts.push(value);
            }
        }
    }
    counts
}

pub fn parse_bins(bininfo: &str, data: &str) -> Option<Table> {
    let edges = parse_edges(bininfo);
    let counts = parse_counts(data);
    if edges.is_empty() || edges.len() != counts.len() {
        return None;
    }
    let mut rows = Vec::with_capacity(edges.len());
    for (i, (edge, count)) in edges.iter().zip(counts.iter()).enumerate() {
        rows.push(vec![
            Some(i as f64),
            Some(edge[0]),
            Some(edge[1]),
            Some(edge[2]),
            Some(edge[3]),
            Some(*count),
        ]);
    }
    Some(Table {
        names: NAMES.iter().map(|s| s.to_string()).collect(),
        rows,
    })
}

pub fn parse_tar_gz(bytes: &[u8]) -> Option<Table> {
    let tar = if bytes.starts_with(&[0x1f, 0x8b]) {
        gunzip(bytes)?
    } else {
        bytes.to_vec()
    };
    let members = tar_members(&tar)?;
    let bin_hit = members.iter().find(|m| m.name.ends_with(BININFO_SUFFIX))?;
    let data_hit = members.iter().find(|m| m.name.ends_with(DATA_SUFFIX))?;
    let bininfo = std::str::from_utf8(tar.get(bin_hit.start..bin_hit.end)?).ok()?;
    let data = std::str::from_utf8(tar.get(data_hit.start..data_hit.end)?).ok()?;
    parse_bins(bininfo, data)
}

pub fn parse_series(bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    let table = parse_tar_gz(bytes)?;
    harvest_table::series_from_table(&table, Some)
}

pub fn component_name(comp: u32) -> Option<&'static str> {
    match comp {
        1 => Some("logp_lo"),
        2 => Some("logp_hi"),
        3 => Some("cosz_lo"),
        4 => Some("cosz_hi"),
        5 => Some("count"),
        _ => None,
    }
}

pub fn names() -> Vec<String> {
    NAMES.iter().map(|name| name.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BINS: &str = "# SampleName LogP_lo LogP_hi CosZ_lo CosZ_hi\n\
sk1-3_fc_subgev_1ring_elike 2.00 2.40 -1.00 -0.84\n\
sk1-3_fc_subgev_1ring_elike 2.00 2.40 -0.84 -0.64\n";

    const DATA: &str = "# Counts\n185.0\n172.0\n";

    #[test]
    fn bins_and_counts_pair_in_order() {
        let table = parse_bins(BINS, DATA).expect("raw tables pair");
        assert_eq!(table.names, names());
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0][5], Some(185.0));
        assert_eq!(table.rows[1][3], Some(-0.84));
        assert_eq!(component_name(5), Some("count"));
        assert!(component_name(0).is_none());
    }

    #[test]
    fn foreign_or_missing_tar_stays_unread() {
        assert!(parse_bins(BINS, "# Counts\n185.0\n").is_none());
        assert!(parse_tar_gz(b"XXXX").is_none());
        assert!(parse_tar_gz(b"").is_none());
    }
}
