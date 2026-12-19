use std::ops::Deref;

struct Payload(Vec<u8>);

impl Deref for Payload {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

struct Decoded(usize);

impl Decoded {
    fn try_from(payload: Payload) -> Result<Self, ()> {
        Ok(Self(200 + payload.len()))
    }
}

impl TryFrom<Payload> for Decoded {
    type Error = ();

    fn try_from(payload: Payload) -> Result<Self, Self::Error> {
        if payload.is_empty() {
            return Err(());
        }
        Ok(Self(payload.len()))
    }
}

impl TryFrom<&[u8]> for Decoded {
    type Error = ();

    fn try_from(slice: &[u8]) -> Result<Self, Self::Error> {
        Ok(Self(100 + slice.len()))
    }
}

fn decode(payload: Payload) -> Result<Decoded, ()> {
    payload.try_into()
}

fn decode_with_question_mark(payload: Payload) -> Result<Decoded, ()> {
    let decoded: Decoded = payload.try_into()?;
    Ok(decoded)
}

struct Plain(u8);
struct PlainDecoded(u8);

impl PlainDecoded {
    fn try_from(value: Plain) -> Result<Self, ()> {
        Ok(Self(value.0 + 100))
    }
}

impl TryFrom<Plain> for PlainDecoded {
    type Error = ();

    fn try_from(value: Plain) -> Result<Self, Self::Error> {
        Ok(Self(value.0))
    }
}

fn main() {
    let payload = Payload(vec![1, 2, 3]);
    let view: &[u8] = &payload;
    let borrowed: Decoded = view.try_into().unwrap();
    println!("{} {}", borrowed.0, decode(payload).unwrap().0);
    println!("{}", decode_with_question_mark(Payload(vec![0])).unwrap().0);
    println!("{}", decode(Payload(Vec::new())).is_err());
    println!("{}", Decoded::try_from(Payload(vec![1, 2, 3])).unwrap().0);

    let plain: Result<PlainDecoded, ()> = Plain(7).try_into();
    println!("{} {}", plain.unwrap().0, PlainDecoded::try_from(Plain(7)).unwrap().0);
}
