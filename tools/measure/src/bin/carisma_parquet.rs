use std::fs;
use std::sync::Arc;

use arrow::array::{Float64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::arrow::ArrowWriter;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let input = args.get(1).ok_or("input csv absent")?;
    let output = args.get(2).ok_or("output parquet absent")?;

    let text = fs::read_to_string(input)?;
    let mut date = Vec::new();
    let mut time = Vec::new();
    let mut x = Vec::new();
    let mut y = Vec::new();
    let mut z = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.len() < 5 {
            continue;
        }
        date.push(cells[0].to_string());
        time.push(cells[1].to_string());
        x.push(cells[2].parse::<f64>()?);
        y.push(cells[3].parse::<f64>()?);
        z.push(cells[4].parse::<f64>()?);
    }

    let schema = Arc::new(Schema::new(vec![
        Field::new("date", DataType::Utf8, false),
        Field::new("time", DataType::Utf8, false),
        Field::new("x_nt", DataType::Float64, false),
        Field::new("y_nt", DataType::Float64, false),
        Field::new("z_nt", DataType::Float64, false),
    ]));

    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(date)),
            Arc::new(StringArray::from(time)),
            Arc::new(Float64Array::from(x)),
            Arc::new(Float64Array::from(y)),
            Arc::new(Float64Array::from(z)),
        ],
    )?;

    let file = fs::File::create(output)?;
    let mut writer = ArrowWriter::try_new(file, schema, None)?;
    writer.write(&batch)?;
    writer.close()?;

    let file = fs::File::open(output)?;
    let reader = ParquetRecordBatchReaderBuilder::try_new(file)?.build()?;
    let mut rows = 0usize;
    for batch in reader {
        rows += batch?.num_rows();
    }
    println!("{output}: {rows} rows");
    Ok(())
}
