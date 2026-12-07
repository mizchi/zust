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

struct Choice(u16);

enum Decision<T> {
    Value(T),
}

impl Choice {
    fn into<T: Default>(&self) -> Decision<T> {
        Decision::Value(T::default())
    }
}

impl From<&Choice> for Decision<u8> {
    fn from(choice: &Choice) -> Self {
        Self::Value(choice.0 as u8)
    }
}

fn word(value: u16) -> u16 {
    value + 10
}

fn inherent(value: &Choice) -> u16 {
    match value.into() {
        Decision::Value(value) => word(value),
    }
}

struct Source;

enum Parsed<T> {
    Payload(T),
}

impl From<Source> for Parsed<u8> {
    fn from(_: Source) -> Self {
        Self::Payload(1)
    }
}

impl<T> From<Source> for Parsed<Option<T>> {
    fn from(_: Source) -> Self {
        Self::Payload(None)
    }
}

fn use_generic_conversion() -> bool {
    match Source.into() {
        Parsed::<Option<u16>>::Payload(value) => value.is_none(),
    }
}

fn main() {
    println!("{} {}", convert("abc"), convert(""));
    println!("{}", inherent(&Choice(7)));
    println!("{}", use_generic_conversion());
}
