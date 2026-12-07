use std::borrow::Cow;

fn convert<'a>(value: impl Into<Cow<'a, str>>) -> Cow<'a, str> {
    value.into()
}

fn main() {
    let text = String::from("snow");
    let by_bound = convert(&text);
    assert!(by_bound.as_ptr() == text.as_str().as_ptr());
    println!("{}", by_bound);
}
