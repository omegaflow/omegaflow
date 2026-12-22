use std::fs;

use datafusion::datasource::file_format::options::ParquetReadOptions;
use datafusion::prelude::*;
use omegaflow::archivar::fits::{FitsHeader, FitsTable};

#[derive(Debug, PartialEq)]
struct Aggregates {
    n: usize,
    ra_min: f64,
    ra_max: f64,
    dec_min: f64,
    dec_max: f64,
    mag_min: f64,
    mag_max: f64,
    masked: usize,
    bright: usize,
    distant: usize,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let parquet = args.get(1).ok_or("parquet absent")?;
    let fits = args.get(2).ok_or("fits absent")?;

    let ctx = SessionContext::new();
    ctx.register_parquet("kids", parquet, ParquetReadOptions::default())
        .await?;
    let df = ctx
        .sql(
            "SELECT count(*) AS n, min(ra_deg) AS ra_min, max(ra_deg) AS ra_max, \
             min(dec_deg) AS dec_min, max(dec_deg) AS dec_max, \
             min(mag_auto_calib) AS mag_min, max(mag_auto_calib) AS mag_max, \
             sum(CASE WHEN masked = 1 THEN 1 ELSE 0 END) AS masked, \
             sum(CASE WHEN mag_auto_calib > 18.0 THEN 1 ELSE 0 END) AS bright, \
             sum(CASE WHEN zphot_annz2 > 1.0 THEN 1 ELSE 0 END) AS distant \
             FROM kids",
        )
        .await?;
    df.show().await?;

    let buf = fs::read(fits)?;
    let (_, next) = FitsHeader::parse(&buf, 0).ok_or("primary header void")?;
    let (table, _) = FitsTable::parse(&buf, next).ok_or("table absent")?;
    let c_ra = table.column("RAJ2000").ok_or("RAJ2000 absent")?;
    let c_dec = table.column("DECJ2000").ok_or("DECJ2000 absent")?;
    let c_mag = table
        .column("MAG_AUTO_CALIB")
        .ok_or("MAG_AUTO_CALIB absent")?;
    let c_z = table.column("zphot_ANNz2").ok_or("zphot absent")?;
    let c_masked = table.column("masked").ok_or("masked absent")?;

    let mut direct = Aggregates {
        n: 0,
        ra_min: f64::INFINITY,
        ra_max: f64::NEG_INFINITY,
        dec_min: f64::INFINITY,
        dec_max: f64::NEG_INFINITY,
        mag_min: f64::INFINITY,
        mag_max: f64::NEG_INFINITY,
        masked: 0,
        bright: 0,
        distant: 0,
    };
    for row in 0..table.n_rows {
        let ra = table.cell_f64(&buf, row, c_ra).ok_or("RA void")?;
        let dec = table.cell_f64(&buf, row, c_dec).ok_or("DEC void")?;
        let mag = table.cell_f64(&buf, row, c_mag).ok_or("MAG void")?;
        let z = table.cell_f64(&buf, row, c_z).ok_or("zphot void")?;
        let masked = table.cell_i64(&buf, row, c_masked).ok_or("masked void")?;
        direct.n += 1;
        direct.ra_min = direct.ra_min.min(ra);
        direct.ra_max = direct.ra_max.max(ra);
        direct.dec_min = direct.dec_min.min(dec);
        direct.dec_max = direct.dec_max.max(dec);
        direct.mag_min = direct.mag_min.min(mag);
        direct.mag_max = direct.mag_max.max(mag);
        if masked == 1 {
            direct.masked += 1;
        }
        if mag > 18.0 {
            direct.bright += 1;
        }
        if z > 1.0 {
            direct.distant += 1;
        }
    }
    println!("fits: {direct:?}");
    Ok(())
}
