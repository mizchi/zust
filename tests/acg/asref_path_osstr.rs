// `impl AsRef<Path>` / `AsRef<OsStr>` taking a &str, a String, a PathBuf, a &Path and a &PathBuf (chrono's find_tz_file).
// The file it opens is its own, beside the executable
use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
fn find(path: impl AsRef<Path>, dir: &str) -> Result<File, std::io::Error> {
    let path = path.as_ref();
    if path.is_absolute() {
        return File::open(path);
    }
    for folder in &["/nonexistent", dir] {
        if let Ok(f) = File::open(PathBuf::from(folder).join(path)) {
            return Ok(f);
        }
    }
    Err(std::io::ErrorKind::NotFound.into())
}
fn show<P: AsRef<Path>>(p: P) -> String {
    format!("{} {}", p.as_ref().display(), p.as_ref().is_absolute())
}
fn os<S: AsRef<OsStr>>(s: S) -> usize {
    s.as_ref().len()
}
fn main() {
    let file = format!("{}.hosts", std::env::args().next().unwrap());
    std::fs::write(&file, "x").unwrap();
    let (ds, name) = file.rsplit_once('/').unwrap_or((".", file.as_str()));
    let s = name;
    println!("{}", find(s, ds).is_ok());
    println!("{}", find("/nonexistent", ds).is_err());
    println!("{}", find(String::from(file.as_str()), ds).is_ok());
    let pb = PathBuf::from(ds).join(name);
    println!("{}", find(&pb, ds).is_ok());
    println!("{}", find(pb.as_path(), ds).is_ok());
    println!("{}", find(pb.clone(), ds).is_ok());
    println!("{}", show("a/b"));
    println!("{}", show(Path::new("/x/y")));
    println!("{}", show(PathBuf::from("rel")));
    println!("{} {}", os("abc"), os(String::from("abcd")));
    std::fs::remove_file(&file).unwrap();
}
