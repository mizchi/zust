use std::borrow::Cow;

struct Encoded<'a>(&'a str);

impl<'a> From<Encoded<'a>> for Cow<'a, str> {
    fn from(value: Encoded<'a>) -> Self {
        if value.0.is_empty() {
            Cow::Owned("none".to_owned())
        } else {
            Cow::Borrowed(value.0)
        }
    }
}

impl From<Encoded<'_>> for usize {
    fn from(value: Encoded<'_>) -> Self {
        value.0.len()
    }
}

fn convert(input: &str) -> Cow<'_, str> {
    match Encoded(input).into() {
        Cow::Owned(value) => Cow::Owned(value),
        Cow::Borrowed(value) => Cow::Borrowed(value),
    }
}

fn main() {
    println!("{} {}", convert("abc"), convert(""));
}
