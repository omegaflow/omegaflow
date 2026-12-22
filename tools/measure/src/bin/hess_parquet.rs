use std::fs;
use std::sync::Arc;

use arrow::array::{Float64Array, Int64Array};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use omegaflow::archivar::fits::{FitsHeader, FitsTable};
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let input = args.get(1).ok_or("input fits absent")?;
    let output = args.get(2).ok_or("output parquet absent")?;

    let buf = fs::read(input)?;
    let (_, next) = FitsHeader::parse(&buf, 0).ok_or("primary header void")?;
    let (table, _) = FitsTable::parse(&buf, next).ok_or("table absent")?;

    let id = table.column("EVENT_ID").ok_or("EVENT_ID absent")?;
    let time = table.column("TIME").ok_or("TIME absent")?;
    let ra = table.column("RA").ok_or("RA absent")?;
    let dec = table.column("DEC").ok_or("DEC absent")?;
    let energy = table.column("ENERGY").ok_or("ENERGY absent")?;

    let mut ids = Vec::with_capacity(table.n_rows);
    let mut times = Vec::with_capacity(table.n_rows);
    let mut ras = Vec::with_capacity(table.n_rows);
    let mut decs = Vec::with_capacity(table.n_rows);
    let mut energies = Vec::with_capacity(table.n_rows);
    for row in 0..table.n_rows {
        ids.push(table.cell_i64(&buf, row, id).ok_or("EVENT_ID cell void")?);
        times.push(table.cell_f64(&buf, row, time).ok_or("TIME cell void")?);
        ras.push(table.cell_f64(&buf, row, ra).ok_or("RA cell void")?);
        decs.push(table.cell_f64(&buf, row, dec).ok_or("DEC cell void")?);
        energies.push(
            table
                .cell_f64(&buf, row, energy)
                .ok_or("ENERGY cell void")?,
        );
    }

    let schema = Arc::new(Schema::new(vec![
        Field::new("event_id", DataType::Int64, false),
        Field::new("time_s", DataType::Float64, false),
        Field::new("ra_deg", DataType::Float64, false),
        Field::new("dec_deg", DataType::Float64, false),
        Field::new("energy_tev", DataType::Float64, false),
    ]));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int64Array::from(ids)),
            Arc::new(Float64Array::from(times)),
            Arc::new(Float64Array::from(ras)),
            Arc::new(Float64Array::from(decs)),
            Arc::new(Float64Array::from(energies)),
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
