// A `Cow<str>` key hashes by its text, as it compares: an Owned key (from_utf8_lossy's U+FFFD) is found by a Borrowed
// one of the same text, and a String's hash of the text is the same
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
fn main() {
    let owned = String::from_utf8_lossy(b"a\xff");
    let borrowed = String::from_utf8_lossy("a\u{FFFD}".as_bytes());
    println!("{} {}", matches!(owned, Cow::Owned(_)), matches!(borrowed, Cow::Borrowed(_)));
    let mut m: HashMap<Cow<str>, i32> = HashMap::new();
    m.insert(String::from_utf8_lossy(b"a\xff"), 1);
    println!("{:?} {}", m.get(&borrowed), m.contains_key(&borrowed));
    for i in 0..40 {
        m.insert(Cow::Owned(format!("k{i}")), i);
    }
    let hits = (0..40).filter(|i| m.get(&Cow::Borrowed(format!("k{i}").as_str())) == Some(i)).count();
    println!("{} {}", hits, m.len());
    let mut s: HashSet<Cow<str>> = HashSet::new();
    s.insert(borrowed);
    println!("{} {}", s.insert(owned), s.len());
}
