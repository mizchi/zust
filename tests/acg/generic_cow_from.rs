// axum-core passes Cow to an overloaded From method and constrains the result through Body::Data.
use std::borrow::Cow;

struct Payload(Vec<u8>);

impl From<&[u8]> for Payload {
    fn from(data: &[u8]) -> Self {
        Self(data.to_vec())
    }
}

impl From<Vec<u8>> for Payload {
    fn from(data: Vec<u8>) -> Self {
        Self(data)
    }
}

impl From<&str> for Payload {
    fn from(data: &str) -> Self {
        Self(data.as_bytes().to_vec())
    }
}

impl From<String> for Payload {
    fn from(data: String) -> Self {
        Self(data.into_bytes())
    }
}

struct Full<D>(D);

impl<D> Full<D> {
    fn new(data: D) -> Self {
        Self(data)
    }
}

impl<D: From<Payload>> From<Payload> for Full<D> {
    fn from(data: Payload) -> Self {
        Self::new(D::from(data))
    }
}

impl<D, B> From<Cow<'static, B>> for Full<D>
where
    D: From<&'static B> + From<B::Owned>,
    B: ToOwned + ?Sized,
{
    fn from(input: Cow<'static, B>) -> Self {
        match input {
            Cow::Borrowed(borrowed) => Self::new(D::from(borrowed)),
            Cow::Owned(owned) => Self::new(D::from(owned)),
        }
    }
}

trait Message {
    type Data;
    fn data(self) -> Self::Data;
}

impl<D> Message for Full<D> {
    type Data = D;
    fn data(self) -> D {
        self.0
    }
}

fn check_message<M: Message<Data = Payload>>(message: M, expected: &[u8]) {
    assert_eq!(message.data().0.as_slice(), expected);
}

fn main() {
    let bytes: Cow<'static, [u8]> = Cow::Borrowed(b"slice");
    check_message(Full::from(bytes), b"slice");
    let text: Cow<'static, str> = Cow::Owned("text".to_string());
    check_message(Full::from(text), b"text");
}
