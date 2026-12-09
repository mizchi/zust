// `&mut it.map(f)` given where a `&mut dyn Iterator<Item = X>` is wanted: the adapter as that object, its Item
// what the closure or fn gives (cc's objects / env pairs)
use std::ffi::OsString;
use std::path::{Path, PathBuf};
fn count(objs: &mut dyn Iterator<Item = &Path>) -> usize { objs.map(|p| p.as_os_str().len()).sum() }
fn pairs(vars: &mut dyn Iterator<Item = (OsString, OsString)>) -> usize { vars.map(|(k, v)| k.len() + v.len()).sum() }
fn a(objects: Vec<PathBuf>) -> usize { count(&mut objects.iter().map(AsRef::as_ref)) }
fn b(v: Vec<(String, String)>) -> usize { pairs(&mut v.into_iter().map(|(key, value)| (key.into(), value.into()))) }
fn main() {
    println!("{} {}", a(vec![PathBuf::from("ab"), PathBuf::from("c")]), b(vec![("k".into(), "vv".into())]));
}
