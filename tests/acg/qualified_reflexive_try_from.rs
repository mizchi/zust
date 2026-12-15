use std::convert::{Infallible, TryFrom};

struct HeaderName(usize);
struct InvalidHeader;

impl TryFrom<&str> for HeaderName {
    type Error = InvalidHeader;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.is_empty() {
            return Err(InvalidHeader);
        }
        Ok(Self(value.len()))
    }
}

#[derive(Debug)]
struct RequestError;
impl From<InvalidHeader> for RequestError {
    fn from(_: InvalidHeader) -> Self { Self }
}
impl From<Infallible> for RequestError {
    fn from(_: Infallible) -> Self { Self }
}

fn header<K>(key: K) -> Result<HeaderName, RequestError>
where
    HeaderName: TryFrom<K>,
    <HeaderName as TryFrom<K>>::Error: Into<RequestError>,
{
    match <HeaderName as TryFrom<K>>::try_from(key) {
        Ok(name) => Ok(name),
        Err(err) => Err(err.into()),
    }
}

fn main() {
    assert_eq!(header("x").unwrap().0, 1);
    assert_eq!(header(HeaderName(42)).unwrap().0, 42);
}
