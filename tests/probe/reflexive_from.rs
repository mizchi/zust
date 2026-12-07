#[derive(Debug)]
struct Wrapper(String);
impl From<String> for Wrapper {
    fn from(value: String) -> Self { Self(value) }
}

fn convert<E: From<String>>(value: String) -> E {
    E::from(value)
}

struct Inherent(u32);
impl Inherent {
    fn from(value: Inherent) -> Self { Self(value.0 + 4) }
}

mod fallback {
    pub struct Span(pub u32);
}
use crate::fallback as imp;

fn from_fallback(inner: fallback::Span) -> imp::Span {
    imp::Span::from(inner)
}

fn main() {
    let owned = String::from("owned");
    let same = String::from(owned);
    assert_eq!(same, "owned");
    let same = Vec::from(vec![1u8, 5]);
    assert_eq!(same, [1, 5]);
    assert_eq!(u32::from(7u32), 7);
    let identity: String = convert(String::from("identity"));
    let other: Wrapper = convert(String::from("converted"));
    let from_other = Wrapper::from(other);
    assert_eq!(identity, "identity");
    assert_eq!(from_other.0, "converted");
    assert_eq!(Inherent::from(Inherent(11)).0, 15);
    assert_eq!(from_fallback(fallback::Span(42)).0, 42);
    assert_eq!(fallback::Span::from(fallback::Span(43)).0, 43);
}
