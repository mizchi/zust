// `Cow::m(c)` of a `Cow<str>` or a `Cow<Path>`, forms the prelude has as types of their own, is that type's method as
// `c.m()` takes it, not `Cow<[T]>`'s; and a `Cow<Path>`'s clone is a Cow, not the `&str` it derefs to (proptest's
// `Cow::into_owned(source_path.clone())` of a `Cow<Path>`, whose PathBuf's `join` is Path's, not a slice's)
use std::borrow::Cow;
use std::path::{Path, PathBuf};

fn parent_of(source: Cow<Path>) -> PathBuf {
    let mut dir = Cow::into_owned(source.clone());
    dir.pop();
    if dir.join("c").is_file() { dir } else { dir.join("c") }
}

fn main() {
    let a: Cow<str> = Cow::Borrowed("ab");
    let s: String = Cow::into_owned(a.clone());
    let p: Cow<Path> = Cow::Borrowed(Path::new("/x/y"));
    let c = p.clone();
    let q = c.into_owned();
    let b: Cow<[u8]> = Cow::Borrowed(&[1u8, 2]);
    let v = Cow::into_owned(b);
    println!("{} {:?} {:?} {:?} {}", s, q, parent_of(Cow::Owned(PathBuf::from("/a/b"))), v, a);
}
