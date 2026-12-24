// Cow comparisons by == alone, in a program that names none of the comparison traits
use std::borrow::Cow;
use std::path::{Path, PathBuf};
fn main() {
    let a: Cow<[u8]> = Cow::Borrowed(b"xy");
    let v = vec![b'x', b'y'];
    println!("{} {}", a == v, a == Cow::<[u8]>::Owned(v.clone()));
    let x: Cow<i32> = Cow::Owned(1);
    let y: Cow<i32> = Cow::Borrowed(&1);
    println!("{} {}", x == y, x != y);
    let p: Cow<Path> = Cow::Borrowed(Path::new("a"));
    let q: Cow<Path> = PathBuf::from("a").into();
    println!("{} {}", p == q, p == PathBuf::from("b"));
}
