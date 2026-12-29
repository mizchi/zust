// A lookup by a borrowed key (`&str` of a `Cow<str>` or a `String` key, `&[u8]` of a `Vec<u8>` key) where the program's
// trait has a `get` of its own for a HashMap (opentelemetry's `impl Extractor for HashMap<String, String, S>`)
use std::borrow::Cow;
use std::collections::HashMap;

pub trait Extractor {
    fn get(&self, key: &str) -> Option<&str>;
}

impl<S: std::hash::BuildHasher> Extractor for HashMap<String, String, S> {
    fn get(&self, key: &str) -> Option<&str> {
        self.get(&key.to_lowercase()).map(|v| v.as_str())
    }
}

fn main() {
    let mut m: HashMap<Cow<'static, str>, u8> = HashMap::new();
    m.insert(Cow::Borrowed("a"), 1);
    let s = String::from("a");
    println!("{:?} {}", m.get(s.as_str()), m.contains_key("b"));
    let mut n: HashMap<String, u8> = HashMap::new();
    n.insert("b".into(), 2);
    println!("{:?}", n.get("b"));
    if let Some(x) = n.get_mut("b") {
        *x += 1;
    }
    let missing = n.get_mut("c").is_none();
    println!("{:?} {}", n.get("b"), missing);
    let mut v: HashMap<Vec<u8>, u8> = HashMap::new();
    v.insert(vec![1], 3);
    println!("{:?}", v.get(&[1u8][..]));
    let mut h: HashMap<String, String> = HashMap::new();
    h.insert("key".into(), "value".into());
    println!("{:?} {:?}", Extractor::get(&h, "KEY"), h.get("key"));
}
