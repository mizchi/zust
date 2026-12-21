// `&Box<String>` where a `&str` is expected, `&Box<Vec<T>>` where a `&[T]` is: two steps of the deref coercion, the
// Box's contents and then their deref (target-lexicon 0.13.6's `CustomVendor::Owned(s) => s` for a `&str` result)
enum CustomVendor {
    Owned(Box<String>),
    Static(&'static str),
}
impl CustomVendor {
    fn as_str(&self) -> &str {
        match self {
            CustomVendor::Owned(s) => s,
            CustomVendor::Static(s) => s,
        }
    }
}

fn bytes(b: &Box<Vec<u8>>) -> &[u8] { b }

fn sorted(b: &mut Box<Vec<u8>>) -> &mut [u8] {
    let s: &mut [u8] = b;
    s.sort();
    s
}

fn main() {
    println!("{} {}", CustomVendor::Owned(Box::new("a".to_string())).as_str(), CustomVendor::Static("b").as_str());
    let v = Box::new(vec![3u8, 1, 2]);
    println!("{:?}", bytes(&v));
    let mut w = v.clone();
    println!("{:?}", sorted(&mut w));
    let name = Box::new(String::from("ab"));
    let s: &str = &name;
    let t: &str = if s.len() > 1 { &name } else { "short" };
    println!("{} {}", s, t);
}
