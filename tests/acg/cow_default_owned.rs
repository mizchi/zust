use std::borrow::Cow;
fn replace<'s>(src: &'s str, to: &str) -> Cow<'s, str> {
    let mut result = Cow::default();
    result += &src[0..1];
    if !to.is_empty() {
        result.to_mut().push_str(to);
    }
    result += &src[1..];
    result
}

#[derive(Clone, Debug)]
struct Value(u32);
impl Default for Value {
    fn default() -> Self {
        Value(42)
    }
}
fn main() {
    let word: Cow<str> = Cow::default();
    let bytes: Cow<[u8]> = Default::default();
    let value: Cow<Value> = Cow::default();
    println!(
        "{} {} {} {}",
        matches!(word, Cow::Owned(_)),
        matches!(bytes, Cow::Owned(_)),
        matches!(value, Cow::Owned(_)),
        value.0
    );
    let mut text = Cow::default();
    text += "hello";
    text += Cow::Borrowed("!");
    println!("{} {}", text, replace("ab", "XY"));
}
