// A program's `impl AsRef<Path>` type passed to std's `fs` functions by reference, and `&mut PathBuf` as `&mut Path`
// (camino's `Utf8Path::metadata` and `Utf8PathBuf`'s `DerefMut`).

use std::fs;
use std::io;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

#[repr(transparent)]
struct UPath(Path);
struct UBuf(PathBuf);

impl UPath {
    fn new<'a>(s: &'a (impl AsRef<str> + ?Sized)) -> &'a UPath {
        UPath::of(Path::new(s.as_ref()))
    }
    fn of(p: &Path) -> &UPath {
        unsafe { &*(p as *const Path as *const UPath) }
    }
    fn of_mut(p: &mut Path) -> &mut UPath {
        unsafe { &mut *(p as *mut Path as *mut UPath) }
    }
    fn metadata(&self) -> io::Result<fs::Metadata> {
        fs::metadata(self)
    }
    fn symlink_metadata(&self) -> io::Result<fs::Metadata> {
        fs::symlink_metadata(self)
    }
    fn canonicalize(&self) -> io::Result<PathBuf> {
        fs::canonicalize(self)
    }
    fn upper(&mut self) {
        self.0.as_mut_os_str().make_ascii_uppercase();
    }
}
impl AsRef<Path> for UPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}
impl Deref for UBuf {
    type Target = UPath;
    fn deref(&self) -> &UPath {
        UPath::of(&self.0)
    }
}
impl DerefMut for UBuf {
    fn deref_mut(&mut self) -> &mut UPath {
        UPath::of_mut(&mut self.0)
    }
}

fn main() {
    let root = UPath::new("/");
    println!(
        "{} {}",
        root.metadata().unwrap().is_dir(),
        root.symlink_metadata().unwrap().is_dir()
    );
    println!("{:?}", root.canonicalize().unwrap());
    println!("{}", UPath::new("/no/such").metadata().is_err());
    let mut b = UBuf(PathBuf::from("a/b"));
    b.upper();
    println!("{} {}", b.0.display(), b.metadata().is_err());
}
