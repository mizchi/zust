// A `Cow<str>` key orders by its text, as it compares and hashes: an Owned key (from_utf8_lossy's U+FFFD) is found
// by a Borrowed one of the same text in a BTreeMap / BTreeSet, with no second entry
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
fn main() {
    let mut m: BTreeMap<Cow<str>, i32> = BTreeMap::new();
    m.insert(String::from_utf8_lossy(b"b\xff"), 1);
    m.insert(Cow::Borrowed("a"), 0);
    m.insert(Cow::Owned("c".to_string()), 2);
    let k = String::from_utf8_lossy("b\u{FFFD}".as_bytes());
    println!("{} {:?}", matches!(k, Cow::Borrowed(_)), m.get(&k));
    m.insert(k, 10);
    println!("{} {:?}", m.len(), m.values().collect::<Vec<_>>());
    let mut s: BTreeSet<Cow<str>> = BTreeSet::new();
    s.insert(Cow::Owned("x".to_string()));
    println!("{} {}", s.insert(Cow::Borrowed("x")), s.contains(&Cow::Borrowed("x")));
}
