// `Path::symlink_metadata`: the link's own metadata, as `fs::symlink_metadata` (zip's `dir.join(name).symlink_metadata()`)
use std::path::{Path, PathBuf};

fn main() {
    let dir = std::env::temp_dir().join(format!("zsm_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a"), "hi").unwrap();
    std::os::unix::fs::symlink(dir.join("a"), dir.join("l")).unwrap();
    let name = "l";
    println!("{}", dir.join(name).symlink_metadata().is_ok());
    println!("{}", dir.join(name).symlink_metadata().unwrap().file_type().is_symlink());
    println!("{}", dir.join("missing").symlink_metadata().is_ok());
    let p: &Path = &dir;
    println!("{}", p.symlink_metadata().unwrap().is_dir());
    let b: PathBuf = dir.join("a");
    println!("{} {}", b.symlink_metadata().unwrap().len(), b.as_path().symlink_metadata().unwrap().is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}
