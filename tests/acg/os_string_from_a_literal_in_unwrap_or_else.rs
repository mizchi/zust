// `.unwrap_or_else(|| "dwp".into())` of an `Option<OsString>`.
use std::path::{Path, PathBuf};
fn f(path: &Path) -> PathBuf {
    let mut p = path.to_path_buf();
    let ext = path
        .extension()
        .map(|prev| {
            let mut prev = prev.to_os_string();
            prev.push(".dwp");
            prev
        })
        .unwrap_or_else(|| "dwp".into());
    p.set_extension(ext);
    p
}
fn main() {
    println!("{:?} {:?}", f(Path::new("a/b.so")), f(Path::new("a/b")));
}
