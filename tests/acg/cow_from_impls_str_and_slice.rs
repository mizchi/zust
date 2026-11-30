// #303: a program's From impls for Cow<str> and Cow<[u8]> told apart (`.into()` to each), and `&[u8]`'s into a
// Cow<[u8]>; Cow<[u8]>'s Debug
use std::borrow::Cow;

#[derive(Clone)]
struct Enc<'a>(&'a str);
#[derive(Clone)]
struct Dec<'a>(&'a [u8]);

impl<'a> From<Enc<'a>> for Cow<'a, str> {
    fn from(e: Enc<'a>) -> Self {
        Cow::Borrowed(e.0)
    }
}

impl<'a> From<Dec<'a>> for Cow<'a, [u8]> {
    fn from(d: Dec<'a>) -> Self {
        Cow::Borrowed(d.0)
    }
}

fn bytes(input: &str) -> Cow<'_, [u8]> {
    input.as_bytes().into()
}

fn main() {
    let d: Cow<[u8]> = Dec(b"hi").into();
    let e: Cow<str> = Enc("yo").into();
    println!("{:?} {} {:?}", d, e, bytes("ab"));
}
