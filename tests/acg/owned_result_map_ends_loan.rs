use std::borrow::Cow;

struct Plain<'a>(Cow<'a, [u8]>);
struct Message<'a>(Cow<'a, [u8]>);

impl<'a> TryFrom<Plain<'a>> for Message<'a> {
    type Error = ();
    fn try_from(value: Plain<'a>) -> Result<Self, Self::Error> { Ok(Message(value.0)) }
}

impl Message<'_> {
    fn into_owned(self) -> Message<'static> { Message(Cow::Owned(self.0.into_owned())) }
}

fn deframe(bytes: &mut [u8]) -> Result<Option<Plain<'_>>, ()> {
    Ok(Some(Plain(Cow::Borrowed(bytes))))
}

fn main() {
    let mut input = vec![3u8, 5];
    let result = deframe(&mut input)
        .map(|opt| opt.map(|plain| Message::try_from(plain).map(|msg| msg.into_owned())));
    input.clear();
    let Message(bytes) = result.unwrap().unwrap().unwrap();
    assert_eq!(bytes.as_ref(), &[3, 5]);
}
