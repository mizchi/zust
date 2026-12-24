// `Cow::from(x)` by the argument's type: the `Cow<str>` a struct's own `From` for it gives, not the `Cow<[u8]>` of
// another (url's `Cow::from(percent_encode(..))`), and a str's `Cow<str>` whose methods are a str's
use std::borrow::Cow;

pub struct PercentEncode<'a> {
    bytes: &'a [u8],
}
pub struct PercentDecode<'a> {
    bytes: &'a [u8],
}
pub fn percent_encode(bytes: &[u8]) -> PercentEncode<'_> {
    PercentEncode { bytes }
}
pub fn percent_decode(bytes: &[u8]) -> PercentDecode<'_> {
    PercentDecode { bytes }
}
impl<'a> From<PercentEncode<'a>> for Cow<'a, str> {
    fn from(e: PercentEncode<'a>) -> Self {
        Cow::Owned(e.bytes.iter().map(|b| format!("%{b:02X}")).collect())
    }
}
impl<'a> From<PercentDecode<'a>> for Cow<'a, [u8]> {
    fn from(d: PercentDecode<'a>) -> Self {
        Cow::Borrowed(d.bytes)
    }
}

fn main() {
    let msg = "hi";
    let enc = Cow::from(percent_encode(msg.as_bytes()));
    println!("{}", enc);
    let bytes = Cow::from(percent_encode(msg.as_bytes())).as_bytes().to_vec();
    println!("{:?}", bytes);
    let dec = Cow::from(percent_decode(b"xy"));
    println!("{:?}", dec);
    let c = Cow::from("ab");
    println!("{:?}", c.as_bytes());
    let d: Cow<str> = Cow::from("cd");
    println!("{:?} {}", d.as_bytes(), d.len());
    println!("{}", Cow::from("ef").len());
    println!("{}", Cow::from("gh").to_uppercase());
}
