use std::fs;

use omegaflow::sha256::sha256_hex;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let table = args.get(1).ok_or("artifacts table absent")?;
    let root = args.get(2).map(String::as_str).unwrap_or(".");

    let text = fs::read_to_string(table)?;
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().ok_or("header absent")?.split('\t').collect();
    let col = |name: &str| -> Result<usize, String> {
        header
            .iter()
            .position(|h| *h == name)
            .ok_or(format!("column {name} absent"))
    };
    let c_id = col("artifact_id")?;
    let c_role = col("role")?;
    let c_path = col("path")?;
    let c_bytes = col("bytes")?;
    let c_sha = col("sha256")?;

    let mut checked = 0usize;
    let mut wrong = 0usize;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let id = f[c_id];
        let role = f[c_role];
        let path = format!("{}/{}", root, f[c_path]);
        let bytes: u64 = f[c_bytes].parse()?;
        let listed = f[c_sha].trim();

        let disk = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                println!("{id} {role}: bytes absent at {} ({e})", f[c_path]);
                wrong += 1;
                checked += 1;
                continue;
            }
        };
        let digest = sha256_hex(&disk);
        checked += 1;
        if disk.len() as u64 != bytes {
            println!(
                "{id} {role}: bytes {} on disk, {bytes} listed",
                disk.len()
            );
            wrong += 1;
        }
        if digest != listed {
            println!("{id} {role}: sha256 {digest} on disk, {listed} listed");
            wrong += 1;
        }
        if disk.len() as u64 == bytes && digest == listed {
            println!("{id} {role}: {bytes} B sha256 {digest}");
        }
    }
    println!("checked {checked} artifacts, {wrong} mismatches");
    if wrong > 0 {
        std::process::exit(1);
    }
    Ok(())
}
