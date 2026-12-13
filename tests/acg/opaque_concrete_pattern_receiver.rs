use std::fmt::Display;
trait Label {
    fn label(&self) -> u8;
}

impl<T: Display + ?Sized> Label for &T {
    fn label(&self) -> u8 { 7 }
}

fn opaque<T: Display + ?Sized>(x: &T) -> impl Label {
    x
}

enum Value {
    Str(&'static str),
}
fn run(value: &Value) -> u8 {
    let Value::Str(text) = value;
    text.label()
}

fn in_match(value: &Value) -> u8 {
    match value {
        Value::Str(text) => text.label(),
    }
}

fn in_conditional(value: &Value) -> u8 {
    if let Value::Str(text) = value {
        text.label()
    } else {
        0
    }
}

fn main() {
    assert_eq!(opaque(&2).label(), 7);
    let value = Value::Str("a");
    assert_eq!(run(&value), 7);
    assert_eq!(in_match(&value), 7);
    assert_eq!(in_conditional(&value), 7);
}
