use crate::archivar::text_table;

#[derive(Clone, PartialEq, Debug)]
pub struct Table {
    pub names: Vec<String>,
    pub rows: Vec<Vec<Option<f64>>>,
}

pub const RA_NAMES: &[&str] = &["ra", "right ascension"];
pub const DEC_NAMES: &[&str] = &["dec", "decl", "declination"];

pub fn column_index(names: &[String], wanted: &[&str]) -> Option<usize> {
    names.iter().position(|name| {
        let n = name.trim();
        wanted.iter().any(|w| n.eq_ignore_ascii_case(w))
    })
}

pub fn write_tsv(table: &Table) -> Option<String> {
    text_table::write_table(&table.names, &table.rows)
}

pub fn parse_tsv(bytes: &[u8]) -> Option<Table> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (names, rows) = text_table::parse_table(text)?;
    Some(Table { names, rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        Table {
            names: vec![
                "ra".to_string(),
                "dec".to_string(),
                "z".to_string(),
                "fibermag_u".to_string(),
                "fibermag_g".to_string(),
                "fibermag_r".to_string(),
            ],
            rows: vec![
                vec![
                    Some(38.268433),
                    Some(5.004872),
                    Some(-0.0017),
                    Some(19.216715),
                    Some(16.694424),
                    Some(15.539936),
                ],
                vec![Some(10.0), Some(-2.0), None, Some(12.0), None, Some(11.0)],
            ],
        }
    }

    #[test]
    fn roundtrip_preserves_absence() {
        let t = table();
        let text = write_tsv(&t).unwrap();
        assert_eq!(parse_tsv(text.as_bytes()), Some(t));
    }

    #[test]
    fn parse_tsv_rejects_foreign_text_and_truncation() {
        assert!(parse_tsv(b"").is_none());
        assert!(parse_tsv(b"XXXX").is_none());
        let good = write_tsv(&table()).unwrap();
        assert!(parse_tsv(&good.as_bytes()[..good.len() - 1]).is_none());
    }

    #[test]
    fn parse_tsv_rejects_ragged_rows() {
        assert!(parse_tsv(b"ra\tdec\n1\n").is_none());
        assert!(parse_tsv(b"ra\tdec\n1\t2\textra\n").is_none());
    }

    #[test]
    fn column_index_reads_ra_dec_by_name_and_refuses_absence() {
        let names = vec![
            "DM".to_string(),
            "RA".to_string(),
            "declination".to_string(),
        ];
        assert_eq!(column_index(&names, RA_NAMES), Some(1));
        assert_eq!(column_index(&names, DEC_NAMES), Some(2));
        assert_eq!(column_index(&names, &["flux"]), None);
    }

    #[test]
    fn parse_tsv_refuses_non_finite_values() {
        let nan = Table {
            names: vec!["ra".to_string()],
            rows: vec![vec![Some(f64::NAN)]],
        };
        assert!(write_tsv(&nan).is_none());
        let inf = Table {
            names: vec!["ra".to_string()],
            rows: vec![vec![Some(f64::INFINITY)]],
        };
        assert!(write_tsv(&inf).is_none());
    }
}
