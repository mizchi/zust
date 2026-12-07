use std::borrow::Cow;

fn decode(input: &[u8]) -> Cow<'_, [u8]> {
    if input.first() == Some(&b'%') {
        Cow::Owned(vec![b'a'])
    } else {
        Cow::Borrowed(input)
    }
}

fn decode_or_reuse(input: Cow<'_, str>) -> Cow<'_, [u8]> {
    let decoded = decode(input.as_bytes());
    let output = match decoded {
        Cow::Owned(bytes) => Cow::Owned(bytes),
        Cow::Borrowed(_) => match input {
            Cow::Borrowed(text) => Cow::Borrowed(text.as_bytes()),
            Cow::Owned(text) => Cow::Owned(text.into_bytes()),
        },
    };
    output
}

fn main() {
    println!("{:?}", decode_or_reuse(Cow::Borrowed("b")));
    println!("{:?}", decode_or_reuse(Cow::Borrowed("%")));
    println!("{:?}", decode_or_reuse(Cow::Owned("c".to_owned())));
}
