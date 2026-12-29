// A call's result keeps what the lifetime of its Cow names: here also the `&mut` argument's own
use std::borrow::Cow;
struct Tokens<'t> {
    items: &'t [u8],
}
fn words<'i>(input: &mut Tokens<'i>, source: &'i str) -> Vec<Cow<'i, str>> {
    input.items = &input.items[1..];
    vec![
        Cow::Borrowed(source),
        Cow::Borrowed(std::str::from_utf8(input.items).unwrap()),
    ]
}
fn parse(source: &str) -> Vec<Cow<'_, str>> {
    let lengths = vec![65, 66];
    let mut input = Tokens { items: &lengths };
    let words = words(&mut input, source);
    words
}
fn main() {
    println!("{:?}", parse("a"));
}
