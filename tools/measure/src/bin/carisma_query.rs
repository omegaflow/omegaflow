use std::fs;

use datafusion::datasource::file_format::options::ParquetReadOptions;
use datafusion::prelude::*;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let parquet = args.get(1).ok_or("parquet absent")?;
    let csv = args.get(2).ok_or("csv absent")?;

    let ctx = SessionContext::new();
    ctx.register_parquet("carisma", parquet, ParquetReadOptions::default())
        .await?;
    let df = ctx
        .sql(
            "SELECT count(*) AS n, min(x_nt) AS xmin, max(x_nt) AS xmax, \
             min(y_nt) AS ymin, max(y_nt) AS ymax, min(z_nt) AS zmin, max(z_nt) AS zmax \
             FROM carisma",
        )
        .await?;
    df.show().await?;

    let text = fs::read_to_string(csv)?;
    let mut n = 0usize;
    let mut xmin = f64::INFINITY;
    let mut xmax = f64::NEG_INFINITY;
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    let mut zmin = f64::INFINITY;
    let mut zmax = f64::NEG_INFINITY;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let c: Vec<&str> = line.split(',').collect();
        if c.len() < 5 {
            continue;
        }
        let x: f64 = c[2].parse()?;
        let y: f64 = c[3].parse()?;
        let z: f64 = c[4].parse()?;
        n += 1;
        xmin = xmin.min(x);
        xmax = xmax.max(x);
        ymin = ymin.min(y);
        ymax = ymax.max(y);
        zmin = zmin.min(z);
        zmax = zmax.max(z);
    }
    println!(
        "csv: n={n} x=[{xmin}, {xmax}] y=[{ymin}, {ymax}] z=[{zmin}, {zmax}]"
    );
    Ok(())
}
