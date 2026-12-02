// `impl AsRef<Path>` / `AsRef<OsStr>` taking a &str, a String, a PathBuf, a &Path and a &PathBuf (chrono's find_tz_file)
use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
fn find(path: impl AsRef<Path>) -> Result<File, std::io::Error> {
    let path = path.as_ref();
    if path.is_absolute() {
        return File::open(path);
    }
    for folder in &["/nonexistent", "/etc"] {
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
    let s = "hosts";
    println!("{}", find(s).is_ok());
    println!("{}", find("/nonexistent").is_err());
    println!("{}", find(String::from("/etc/hosts")).is_ok());
    let pb = PathBuf::from("/etc").join("hosts");
    println!("{}", find(&pb).is_ok());
    println!("{}", find(pb.as_path()).is_ok());
    println!("{}", find(pb.clone()).is_ok());
    println!("{}", show("a/b"));
    println!("{}", show(Path::new("/x/y")));
    println!("{}", show(PathBuf::from("rel")));
    println!("{} {}", os("abc"), os(String::from("abcd")));
}
