// `x.into()` into x's own type (std's `From<T> for T`) where the type derefs to a str or a slice (`Cow<str>`): the
// value itself, which holds no loan of x (quick-xml's `let raw = raw.into();` of an `impl Into<Cow<'a, str>>` given a
// Cow, then returned): not the target's `From<&str>` of what it derefs to
use std::borrow::Cow;

fn escape<'a>(raw: impl Into<Cow<'a, str>>) -> Cow<'a, str> {
    let raw = raw.into();
    let mut escaped: Option<String> = None;
    let mut pos = 0;
    for (i, b) in raw.bytes().enumerate() {
        if b == b'&' {
            let e = escaped.get_or_insert_with(|| String::with_capacity(raw.len()));
            e.push_str(&raw[pos..i]);
            e.push_str("&amp;");
            pos = i + 1;
        }
    }
    if let Some(mut escaped) = escaped {
        if let Some(raw) = raw.get(pos..) {
            escaped.push_str(raw);
        }
        Cow::Owned(escaped)
    } else {
        raw
    }
}

fn same<'a>(p: Cow<'a, str>) -> Cow<'a, str> {
    let r: Cow<'a, str> = p.into();
    let _n = r.len();
    r
}

fn generic<'a, T: Into<Cow<'a, [u8]>>>(t: T) -> Cow<'a, [u8]> {
    let c = t.into();
    if c.len() > 2 { c } else { Cow::Owned(vec![0]) }
}

struct Attr<'a> {
    value: Cow<'a, str>,
}

fn attr<'a>(val: (&'a str, Cow<'a, str>)) -> Attr<'a> {
    Attr { value: escape(val.1) }
}

fn main() {
    let b: Cow<str> = Cow::Borrowed("a&b");
    let o: Cow<str> = Cow::Owned(String::from("plain"));
    println!("{} {} {}", escape(b), escape(o), escape("x&y&z"));
    println!("{}", matches!(escape(Cow::Borrowed("no amp")), Cow::Borrowed(_)));
    println!("{}", same(Cow::Borrowed("kept")));
    let bytes: &[u8] = &[1, 2, 3];
    println!("{:?} {:?}", generic(Cow::Borrowed(bytes)), generic(vec![9u8]));
    println!("{}", attr(("k", Cow::Borrowed("q&a"))).value);
}
