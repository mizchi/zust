// std fns of OsString / PathBuf named as values, `Box<str>` Clone, and `Vec<Cow<str>>::join` of a temporary (clap_builder)
use std::ffi::{OsStr, OsString};
use std::borrow::Cow;
fn main() {
    let v = vec![OsString::from("a"), OsString::from("bc")];
    let s: Vec<&OsStr> = v.iter().map(OsString::as_os_str).collect();
    println!("{:?}", s);
    let b: Box<OsStr> = std::ffi::OsString::into_boxed_os_str(OsString::from("x"));
    let p: Box<std::path::Path> = std::path::PathBuf::into_boxed_path(std::path::PathBuf::from("/t"));
    println!("{:?} {:?}", b, p);
    let bs: Box<str> = String::from("hi").into_boxed_str();
    let c = bs.clone();
    println!("{c}");
    let parts: Vec<Cow<'_, str>> = vec![Cow::Borrowed("a"), Cow::Owned("b".to_string())];
    println!("{}", parts.iter().map(|d| match d { Cow::Borrowed(_) => d.clone(), Cow::Owned(e) => Cow::Owned(e.clone()) }).collect::<Vec<_>>().join(" "));
}
