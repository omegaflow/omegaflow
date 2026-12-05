use omegaflow::archivar::mgd77::parse_records;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("file absent")?;
    let bytes = std::fs::read(&path)?;
    let records = parse_records(&bytes).ok_or("mgd77 parse void")?;
    let mut g_min = f64::INFINITY;
    let mut g_max = f64::NEG_INFINITY;
    let mut lat_min = f64::INFINITY;
    let mut lat_max = f64::NEG_INFINITY;
    let mut lon_min = f64::INFINITY;
    let mut lon_max = f64::NEG_INFINITY;
    let mut t_min = f64::INFINITY;
    let mut t_max = f64::NEG_INFINITY;
    for r in &records {
        g_min = g_min.min(r.gravity_mgal);
        g_max = g_max.max(r.gravity_mgal);
        lat_min = lat_min.min(r.lat_deg);
        lat_max = lat_max.max(r.lat_deg);
        lon_min = lon_min.min(r.lon_deg);
        lon_max = lon_max.max(r.lon_deg);
        t_min = t_min.min(r.t_utc);
        t_max = t_max.max(r.t_utc);
    }
    println!(
        "{} records, gravity [{g_min:.2}, {g_max:.2}] mGal, lat [{lat_min:.5}, {lat_max:.5}], lon [{lon_min:.5}, {lon_max:.5}], unix [{t_min:.0}, {t_max:.0}]",
        records.len()
    );
    Ok(())
}
