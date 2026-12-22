use datafusion::datasource::file_format::options::{CsvReadOptions, ParquetReadOptions};
use datafusion::prelude::*;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

struct Stats {
    present: usize,
    lo: Option<f64>,
    hi: Option<f64>,
    text_lo: Option<String>,
    text_hi: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let csv = args.get(1).ok_or("csv absent")?;
    let parquet = args.get(2).ok_or("parquet absent")?;
    let no_header = args.iter().any(|a| a == "--no-header");

    let file = std::fs::File::open(parquet)?;
    let schema = ParquetRecordBatchReaderBuilder::try_new(file)?
        .schema()
        .clone();

    let ctx = SessionContext::new();
    ctx.register_csv(
        "raw",
        csv,
        CsvReadOptions::new()
            .has_header(!no_header)
            .schema(&schema)
            .schema_infer_max_records(10000),
    )
    .await?;
    ctx.register_parquet("tbl", parquet, ParquetReadOptions::default())
        .await?;

    let mut mismatches = 0usize;
    for (index, field) in schema.fields().iter().enumerate() {
        let mut sides = Vec::new();
        for table in ["raw", "tbl"] {
            let df = ctx.sql(&format!("SELECT * FROM {table}")).await?;
            let batches = df.collect().await?;
            let mut stats = Stats {
                present: 0,
                lo: None,
                hi: None,
                text_lo: None,
                text_hi: None,
            };
            let numeric = matches!(
                field.data_type(),
                arrow::datatypes::DataType::Float64 | arrow::datatypes::DataType::Int64
            );
            for batch in &batches {
                let array = batch.column(index);
                for row in 0..array.len() {
                    if array.is_null(row) {
                        continue;
                    }
                    stats.present += 1;
                    if numeric {
                        let v = if let Some(a) =
                            array.as_any().downcast_ref::<arrow::array::Float64Array>()
                        {
                            a.value(row)
                        } else {
                            array
                                .as_any()
                                .downcast_ref::<arrow::array::Int64Array>()
                                .ok_or("numeric column in neither float nor int")?
                                .value(row) as f64
                        };
                        stats.lo = Some(stats.lo.map_or(v, |x: f64| x.min(v)));
                        stats.hi = Some(stats.hi.map_or(v, |x: f64| x.max(v)));
                    } else {
                        let text = if let Some(a) =
                            array.as_any().downcast_ref::<arrow::array::StringArray>()
                        {
                            a.value(row).to_string()
                        } else if let Some(a) = array
                            .as_any()
                            .downcast_ref::<arrow::array::StringViewArray>()
                        {
                            a.value(row).to_string()
                        } else {
                            format!("{array:?}")
                        };
                        if stats.text_lo.as_ref().is_none_or(|x| text < *x) {
                            stats.text_lo = Some(text.clone());
                        }
                        if stats.text_hi.as_ref().is_none_or(|x| text > *x) {
                            stats.text_hi = Some(text);
                        }
                    }
                }
            }
            sides.push(stats);
        }
        let (raw, tbl) = (&sides[0], &sides[1]);
        let same = raw.present == tbl.present
            && raw.lo == tbl.lo
            && raw.hi == tbl.hi
            && raw.text_lo == tbl.text_lo
            && raw.text_hi == tbl.text_hi;
        if !same {
            mismatches += 1;
            println!(
                "{}: differs raw present {} lo {:?} {:?} hi {:?} {:?} | tbl present {} lo {:?} {:?} hi {:?} {:?}",
                field.name(),
                raw.present,
                raw.lo,
                raw.text_lo,
                raw.hi,
                raw.text_hi,
                tbl.present,
                tbl.lo,
                tbl.text_lo,
                tbl.hi,
                tbl.text_hi
            );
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
