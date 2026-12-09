// Looking up a set or map keyed by `Cow<str>` with a `&str` (schemars' `allowed_formats.contains(format)`): std's
// `Cow<str>: Borrow<str>`
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet, BTreeMap};
fn main() {
    let mut a: BTreeSet<Cow<'static, str>> = BTreeSet::new();
    a.insert("x".into());
    a.insert(String::from("y").into());
    let f: &str = "y";
    println!("{} {} {}", a.contains(f), a.contains("x"), a.contains("z"));
    let mut h: HashSet<Cow<'static, str>> = HashSet::new();
    h.insert(Cow::Borrowed("q"));
    println!("{}", h.contains("q"));
    let mut m: BTreeMap<Cow<'static, str>, u8> = BTreeMap::new();
    m.insert("k".into(), 3);
    println!("{:?} {}", m.get("k"), m.contains_key("j"));
    let s: BTreeSet<String> = ["a".to_string()].into_iter().collect();
    println!("{}", s.contains("a"));
}
