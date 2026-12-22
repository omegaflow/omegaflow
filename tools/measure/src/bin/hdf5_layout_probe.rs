use omegaflow::archivar::hdf5::{Hdf5Attribute, Hdf5File, Hdf5Layout};

fn printable(a: &Hdf5Attribute) -> String {
    let s: String = a
        .data
        .iter()
        .map(|b| {
            if (32..127).contains(b) {
                *b as char
            } else {
                '.'
            }
        })
        .collect();
    let t = s.trim_matches('.').trim_matches('\0').trim();
    if t.is_empty() {
        format!(
            "0x{}",
            a.data
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    } else {
        t.to_string()
    }
}

fn walk(
    file: &Hdf5File,
    path: &str,
    name: &str,
    depth: usize,
    chunked: &mut usize,
    deflated: &mut usize,
) {
    let Ok(obj) = file.resolve(name) else {
        return;
    };
    let indent = "  ".repeat(depth);
    if let Some(ds) = &obj.dataspace {
        let shape: Vec<String> = ds.dims.iter().map(|d| d.to_string()).collect();
        let layout = match &obj.layout {
            Some(Hdf5Layout::Contiguous { .. }) => "contiguous".to_string(),
            Some(Hdf5Layout::Compact { .. }) => "compact".to_string(),
            Some(Hdf5Layout::Chunked { chunk_dims, .. }) => {
                let c: Vec<String> = chunk_dims.iter().map(|d| d.to_string()).collect();
                format!("chunked [{}]", c.join("x"))
            }
            None => "absent".to_string(),
        };
        let filters: Vec<String> = obj.filters.iter().map(|f| f.id.to_string()).collect();
        if matches!(obj.layout, Some(Hdf5Layout::Chunked { .. })) {
            *chunked += 1;
        }
        if obj.filters.iter().any(|f| f.id == 1) {
            *deflated += 1;
        }
        let read = match file.read_dataset(name) {
            Ok(v) => v.len().to_string(),
            Err(_) => "unread".to_string(),
        };
        println!(
            "{path}: {indent}{name} [{}/{}] {layout} filters [{}] bytes {read}",
            shape.join("x"),
            ds.dims.len(),
            filters.join(",")
        );
    } else if depth > 0 {
        println!("{path}: {indent}{name} group");
    }
    for a in &obj.attrs {
        println!("{path}: {indent}  @{} = {}", a.name, printable(a));
    }
    if obj.is_group {
        for l in &obj.links {
            if l.addr == u64::MAX {
                continue;
            }
            let child = format!("{name}/{}", l.name);
            walk(file, path, &child, depth + 1, chunked, deflated);
        }
    }
}

fn run(path: &str) -> (usize, usize) {
    let Ok(buf) = std::fs::read(path) else {
        println!("{path}: unreadable");
        return (0, 0);
    };
    let Ok(file) = Hdf5File::parse(&buf) else {
        println!("{path}: not HDF5");
        return (0, 0);
    };
    let Ok(root) = file.root() else {
        println!("{path}: no root group");
        return (0, 0);
    };
    let mut chunked = 0usize;
    let mut deflated = 0usize;
    for a in &root.attrs {
        println!("{path}: @{} = {}", a.name, printable(a));
    }
    for l in &root.links {
        if l.addr == u64::MAX {
            continue;
        }
        walk(&file, path, &l.name, 1, &mut chunked, &mut deflated);
    }
    println!("{path}: {chunked} chunked, {deflated} deflated");
    (chunked, deflated)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: hdf5_layout_probe <file.h5|.nc> [...]");
        std::process::exit(2);
    }
    let mut chunked = 0usize;
    let mut deflated = 0usize;
    for a in &args {
        let (c, d) = run(a);
        chunked += c;
        deflated += d;
    }
    println!("total: {chunked} chunked datasets, {deflated} deflated");
    std::process::exit(if chunked > 0 && deflated > 0 { 0 } else { 1 });
}
