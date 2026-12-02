use std::fs::{self, DirEntry, FileType};

fn kind(d: &DirEntry) -> &'static str {
    let t: FileType = d.file_type().unwrap();
    if t.is_dir() { "dir" } else if t.is_symlink() { "link" } else if t.is_file() { "file" } else { "other" }
}

fn main() {
    let name = format!("zust_rd_{}", std::process::id());
    let root = std::env::temp_dir().join(&name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("sub").join("deep")).unwrap();
    fs::write(root.join("a.txt"), "x").unwrap();
    fs::write(root.join("sub").join("b.txt"), "yy").unwrap();
    let mut v: Vec<(String, &'static str, u64)> = fs::read_dir(&root)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let len = if e.file_type().unwrap().is_file() { e.metadata().unwrap().len() } else { 0 };
            (e.file_name().into_string().unwrap(), kind(&e), len)
        })
        .collect();
    v.sort();
    println!("{:?}", v);
    let mut n = 0;
    for e in fs::read_dir(root.join("sub")).unwrap() {
        let p = e.unwrap().path();
        if p.ends_with("b.txt") {
            n += 1;
        }
    }
    println!("{}", n);
    println!("{}", fs::read_dir(root.join("missing")).is_err());
    fs::create_dir(root.join("empty")).unwrap();
    fs::remove_dir(root.join("empty")).unwrap();
    println!("{}", fs::create_dir(root.join("sub")).is_err());
    fs::remove_dir_all(&root).unwrap();
    println!("{}", fs::metadata(&root).is_err());
}
