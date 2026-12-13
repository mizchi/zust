use std::borrow::Cow;

struct Certificate<'a>(&'a [u8]);

impl AsRef<[u8]> for Certificate<'_> {
    fn as_ref(&self) -> &[u8] {
        self.0
    }
}

struct Owned(Vec<u8>);

impl Owned {
    fn from_der(data: &[u8]) -> Result<Self, ()> {
        if data.is_empty() {
            Err(())
        } else {
            Ok(Self(data.to_vec()))
        }
    }
}

impl From<Owned> for Cow<'_, [u8]> {
    fn from(value: Owned) -> Self {
        Cow::Owned(value.0)
    }
}

fn certificates(input: Vec<Certificate<'_>>) -> Result<Vec<Cow<'_, [u8]>>, ()> {
    input.iter()
        .map(|der| Owned::from_der(der.as_ref()).map(Into::into))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|()| ())
}

enum Value<'a> {
    Owned(Vec<u8>),
    Borrowed(&'a [u8]),
}

fn owned<'a>() -> Vec<Value<'a>> {
    let local = [1u8, 2, 3];
    let input = vec![&local[..]];
    let result = input.iter().map(|data| Value::Owned(data.to_vec())).collect();
    result
}

fn copied<'a>(input: Vec<&'a [u8]>) -> Vec<Value<'a>> {
    input.iter().map(|data| Value::Borrowed(data)).collect()
}

fn main() {
    assert_eq!(certificates(vec![Certificate(b"one")]).unwrap()[0].as_ref(), b"one");
    assert!(certificates(vec![Certificate(b"")]).is_err());
    assert!(matches!(&owned()[0], Value::Owned(data) if data.as_slice() == &[1, 2, 3]));
    assert!(matches!(&copied(vec![b"two"])[0], Value::Borrowed(data) if *data == b"two"));
}
