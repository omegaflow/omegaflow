use std::fs;
use std::sync::Arc;

use arrow::array::{Float64Array, Int64Array, StringArray};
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

    let c_id = table.column("ID").ok_or("ID absent")?;
    let c_ra = table.column("RAJ2000").ok_or("RAJ2000 absent")?;
    let c_dec = table.column("DECJ2000").ok_or("DECJ2000 absent")?;
    let c_mag = table
        .column("MAG_AUTO_CALIB")
        .ok_or("MAG_AUTO_CALIB absent")?;
    let c_err = table.column("MAGERR_AUTO").ok_or("MAGERR_AUTO absent")?;
    let c_z = table.column("zphot_ANNz2").ok_or("zphot_ANNz2 absent")?;
    let c_mask = table.column("MASK").ok_or("MASK absent")?;
    let c_masked = table.column("masked").ok_or("masked absent")?;

    let n = table.n_rows;
    let mut id = Vec::with_capacity(n);
    let mut ra = Vec::with_capacity(n);
    let mut dec = Vec::with_capacity(n);
    let mut mag = Vec::with_capacity(n);
    let mut err = Vec::with_capacity(n);
    let mut z = Vec::with_capacity(n);
    let mut mask = Vec::with_capacity(n);
    let mut masked = Vec::with_capacity(n);
    for row in 0..n {
        id.push(
            table
                .cell_str(&buf, row, c_id)
                .ok_or("ID void")?
                .to_string(),
        );
        ra.push(table.cell_f64(&buf, row, c_ra).ok_or("RA void")?);
        dec.push(table.cell_f64(&buf, row, c_dec).ok_or("DEC void")?);
        mag.push(table.cell_f64(&buf, row, c_mag).ok_or("MAG void")?);
        err.push(table.cell_f64(&buf, row, c_err).ok_or("MAGERR void")?);
        z.push(table.cell_f64(&buf, row, c_z).ok_or("zphot void")?);
        mask.push(table.cell_i64(&buf, row, c_mask).ok_or("MASK void")?);
        masked.push(table.cell_i64(&buf, row, c_masked).ok_or("masked void")?);
    }

    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("ra_deg", DataType::Float64, false),
        Field::new("dec_deg", DataType::Float64, false),
        Field::new("mag_auto_calib", DataType::Float64, false),
        Field::new("magerr_auto", DataType::Float64, false),
        Field::new("zphot_annz2", DataType::Float64, false),
        Field::new("mask", DataType::Int64, false),
        Field::new("masked", DataType::Int64, false),
    ]));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(id)),
            Arc::new(Float64Array::from(ra)),
            Arc::new(Float64Array::from(dec)),
            Arc::new(Float64Array::from(mag)),
            Arc::new(Float64Array::from(err)),
            Arc::new(Float64Array::from(z)),
            Arc::new(Int64Array::from(mask)),
            Arc::new(Int64Array::from(masked)),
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
