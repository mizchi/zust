use std::borrow::Cow;
fn bad<'a>(text: String) -> Cow<'a, str> { (&text).into() }
fn main() { let _ = bad(String::from("local")); }
