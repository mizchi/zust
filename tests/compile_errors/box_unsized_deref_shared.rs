use std::ops::{Deref, DerefMut};

struct Text(String);

impl Deref for Text {
    type Target = str;
    fn deref(&self) -> &str { self.0.as_str() }
}

impl DerefMut for Text {
    fn deref_mut(&mut self) -> &mut str { self.0.as_mut_str() }
}

fn invalid(value: &Box<Text>) -> &mut str {
    &mut value[..]
}

fn main() {
    let value = Box::new(Text(String::from("text")));
    let _ = invalid(&value);
}
