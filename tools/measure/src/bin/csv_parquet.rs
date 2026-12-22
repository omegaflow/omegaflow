use std::fs;
use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use parquet::arrow::ArrowWriter;

fn split_record(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let input = args.get(1).ok_or("input csv absent")?;
    let output = args.get(2).ok_or("output parquet absent")?;
    let names_arg = args
        .iter()
        .position(|a| a == "--header")
        .and_then(|i| args.get(i + 1).cloned());

    let text = fs::read_to_string(input)?;
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let names: Vec<String> = match names_arg {
        Some(list) => list.split(',').map(|s| s.trim().to_string()).collect(),
        None => split_record(lines.next().ok_or("header absent")?),
    };
    let mut rows: Vec<Vec<String>> = lines.map(split_record).collect();
    for row in rows.iter_mut() {
        while row.len() < names.len() {
            row.push(String::new());
        }
    }

    let mut kinds = vec![0u8; names.len()];
    for row in &rows {
        for (i, kind) in kinds.iter_mut().enumerate() {
            let cell = row[i].as_str();
            if cell.is_empty() {
                continue;
            }
            if cell.parse::<i64>().is_ok() {
                if *kind < 1 {
                    *kind = 1;
                }
            } else if cell.parse::<f64>().is_ok() {
                if *kind < 2 {
                    *kind = 2;
                }
            } else {
                *kind = 3;
            }
        }
    }

    let mut fields = Vec::with_capacity(names.len());
    let mut columns: Vec<ArrayRef> = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        match kinds[i] {
            3 => {
                fields.push(Field::new(name, DataType::Utf8, true));
                let values: Vec<Option<String>> = rows
                    .iter()
                    .map(|row| {
                        let v = row[i].as_str();
                        if v.is_empty() {
                            None
                        } else {
                            Some(v.to_string())
                        }
                    })
                    .collect();
                columns.push(Arc::new(StringArray::from(values)));
            }
            2 => {
                fields.push(Field::new(name, DataType::Float64, true));
                let values: Vec<Option<f64>> =
                    rows.iter().map(|row| row[i].parse::<f64>().ok()).collect();
                columns.push(Arc::new(Float64Array::from(values)));
            }
            _ => {
                fields.push(Field::new(name, DataType::Int64, true));
                let values: Vec<Option<i64>> =
                    rows.iter().map(|row| row[i].parse::<i64>().ok()).collect();
                columns.push(Arc::new(Int64Array::from(values)));
            }
        }
    }

    let schema = Arc::new(Schema::new(fields));
    let batch = RecordBatch::try_new(schema.clone(), columns)?;
    let file = fs::File::create(output)?;
    let mut writer = ArrowWriter::try_new(file, schema, None)?;
    writer.write(&batch)?;
    writer.close()?;
    println!("{output}: {} rows, {} columns", rows.len(), names.len());
    Ok(())
}
