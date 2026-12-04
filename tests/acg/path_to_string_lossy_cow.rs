// Path's / OsStr's `to_string_lossy` is std's `Cow<'_, str>` (borrowed, a path being text here), so it is no
// `String` where one is asked for (tests/ui typeck/issue-90101.rs) and std's uses of the Cow read as written.
use std::path::{Path, PathBuf};
use std::borrow::Cow;
fn show(s: &str) -> usize { s.len() }
fn main() {
    let p = Path::new("/tmp/a b.txt");
    let c = p.to_string_lossy();
    println!("{c} {} {:?}", c.len(), c);
    let owned: String = p.to_string_lossy().into_owned();
    let s2 = p.to_string_lossy().to_string();
    println!("{owned} {s2} {}", show(&p.to_string_lossy()));
    let pb = PathBuf::from("x/y");
    let l = pb.to_string_lossy();
    println!("{} {}", l, l == "x/y");
    let name = pb.file_name().unwrap().to_string_lossy();
    println!("{name} {}", name.contains('y'));
    let c2: Cow<str> = pb.as_os_str().to_string_lossy();
    println!("{}", matches!(c2, Cow::Borrowed(_)));
    let v: Vec<String> = [p, pb.as_path()].iter().map(|q| q.to_string_lossy().into_owned()).collect();
    println!("{v:?} {}", p.to_string_lossy().replace(' ', "_"));
    let os = std::ffi::OsString::from("os");
    println!("{} {}", os.to_string_lossy(), std::ffi::OsStr::new("z").to_string_lossy());
}
