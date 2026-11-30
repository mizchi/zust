// #303: String::from_utf8_lossy is a Cow<str>: Borrowed when the bytes are UTF-8, Owned with U+FFFD otherwise; its
// text as a &str, owned, and in a string
use std::borrow::Cow;

fn lossy(input: Cow<'_, [u8]>) -> Cow<'_, str> {
    match input {
        Cow::Borrowed(bytes) => String::from_utf8_lossy(bytes),
        Cow::Owned(bytes) => match String::from_utf8_lossy(&bytes) {
            Cow::Borrowed(_) => Cow::Owned(String::from_utf8(bytes).unwrap()),
            Cow::Owned(s) => Cow::Owned(s),
        },
    }
}

fn main() {
    let a = lossy(Cow::Borrowed(b"hi"));
    let b = lossy(Cow::Owned(vec! [b'o', 0xff, b'k']));
    println!("{} {} {}", a, b, matches!(a, Cow::Borrowed(_)));
    main2();
}
fn takes(s: &str) -> usize { s.len() }
fn main2() {
    let b = vec![b'a', 0xff, b'c'];
    let s = String::from_utf8_lossy(&b).to_string();
    let t: String = String::from_utf8_lossy(b"xy").into_owned();
    let l = String::from_utf8_lossy(&b).len();
    let n = takes(&String::from_utf8_lossy(b"abc"));
    let tr = String::from_utf8_lossy(b"  q ").trim().to_string();
    println!("{} {} {} {} {} {:?}", s, t, l, n, tr, String::from_utf8_lossy(&b));
    let mut out = String::new();
    out.push_str(&String::from_utf8_lossy(b"pp"));
    println!("{}", out);
}
