// `-> impl Iterator` of a map through a fn named by its path: a type's inherent method (`PathBuf::as_path`,
// find-msvc-tools'), std's generic `Path::new` (openssl-probe's) and generic fns of the program's (#262)
use std::path::{Path, PathBuf};
struct Sdk { libs: Vec<PathBuf>, names: Vec<String> }
impl Sdk {
    fn libs(&self) -> impl Iterator<Item = &Path> { self.libs.iter().map(PathBuf::as_path) }
    fn names(&self) -> impl Iterator<Item = &str> { self.names.iter().map(String::as_str) }
}
static DIRS: &[&str] = &["/etc/ssl", "relative/certs", "/usr/lib/ssl"];
fn absolute_dirs() -> impl Iterator<Item = &'static Path> { DIRS.iter().map(Path::new).filter(|p| p.is_absolute()) }
fn width<S: AsRef<str> + ?Sized>(s: &S) -> usize { s.as_ref().len() }
fn widths() -> impl Iterator<Item = usize> { DIRS.iter().map(width) }
fn twice<T: Copy + std::ops::Add<Output = T>>(x: &T) -> T { *x + *x }
fn doubled(v: &[u32]) -> impl Iterator<Item = u32> + '_ { v.iter().map(twice) }
fn main() {
    let s = Sdk { libs: vec![PathBuf::from("/sdk/lib"), PathBuf::from("um/x64")], names: vec!["ucrt".to_string(), "um".to_string()] };
    for p in s.libs() { println!("{}", p.display()); }
    println!("{:?}", s.names().collect::<Vec<_>>());
    for p in absolute_dirs() { println!("{}", p.display()); }
    println!("{:?}", widths().collect::<Vec<_>>());
    println!("{:?}", doubled(&[1, 20, 300]).collect::<Vec<_>>());
    let w: Vec<usize> = ["ab", "c"].iter().map(width).collect();
    println!("{:?}", w);
}
