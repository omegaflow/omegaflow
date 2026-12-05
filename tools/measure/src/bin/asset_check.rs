use datafusion::datasource::file_format::options::{CsvReadOptions, ParquetReadOptions};
use datafusion::prelude::*;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let csv = args.get(1).ok_or("csv absent")?;
    let parquet = args.get(2).ok_or("parquet absent")?;

    let ctx = SessionContext::new();
    ctx.register_csv(
        "raw",
        csv,
        CsvReadOptions::new().has_header(true).schema_infer_max_records(10000),
    )
    .await?;
    ctx.register_parquet("tbl", parquet, ParquetReadOptions::default())
        .await?;

    let schema = ctx.table("tbl").await?.schema().clone();
    let mut sums = Vec::new();
    let mut mismatches = 0usize;
    for field in schema.fields() {
        let name = field.name();
        let numeric = matches!(
            field.data_type(),
            arrow::datatypes::DataType::Float64 | arrow::datatypes::DataType::Int64
        );
        let sql = if numeric {
            format!(
                "SELECT count(*) AS n, count({name}) AS present, min({name}) AS lo, max({name}) AS hi FROM {{}}"
            )
        } else {
            format!("SELECT count(*) AS n, count({name}) AS present FROM {{}}")
        };
        for (label, table) in [("raw", "raw"), ("tbl", "tbl")] {
            let df = ctx.sql(&sql.replace("{}", table)).await?;
            let batches = df.collect().await?;
            let row = batches
                .first()
                .ok_or("empty aggregate")?
                .slice(0, 1);
            sums.push((label.to_string(), name.to_string(), row));
        }
        let _ = name;
    }

    let mut by_key: std::collections::BTreeMap<(String, String), Vec<String>> =
        std::collections::BTreeMap::new();
    for (label, name, batch) in &sums {
        let mut cells = Vec::new();
        for col in 0..batch.num_columns() {
            let array = batch.column(col);
            let cell = if array.is_null(0) {
                "null".to_string()
            } else if let Some(v) = array.as_any().downcast_ref::<arrow::array::Float64Array>() {
                format!("{:.9}", v.value(0))
            } else if let Some(v) = array.as_any().downcast_ref::<arrow::array::Int64Array>() {
                v.value(0).to_string()
            } else {
                format!("{array:?}")
            };
            cells.push(cell);
        }
        by_key
            .entry((name.clone(), label.clone()))
            .or_default()
            .extend(cells);
    }

    let mut names = std::collections::BTreeSet::new();
    for (name, _) in by_key.keys() {
        names.insert(name.clone());
    }
    for name in names {
        let raw = by_key.get(&(name.clone(), "raw".to_string()));
        let tbl = by_key.get(&(name.clone(), "tbl".to_string()));
        if raw != tbl {
            mismatches += 1;
            println!("{name}: raw {raw:?} against table {tbl:?}");
        }
    }
    println!(
        "{} columns compared, {mismatches} differ",
        schema.fields().len()
    );
    if mismatches > 0 {
        std::process::exit(1);
    }
    Ok(())
}
