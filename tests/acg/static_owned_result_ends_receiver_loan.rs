use std::borrow::Cow;

#[derive(Clone)]
struct Anchor<'a> {
    subject: Cow<'a, [u8]>,
    key: Cow<'a, [u8]>,
}

struct Certificate<'a>(Cow<'a, [u8]>);

impl Anchor<'_> {
    fn to_owned(&self) -> Anchor<'static> {
        Anchor {
            subject: Cow::Owned(self.subject.to_vec()),
            key: Cow::Owned(self.key.to_vec()),
        }
    }
}

fn parse<'a>(certificate: &'a Certificate<'_>) -> Result<Anchor<'a>, ()> {
    let bytes = certificate.0.as_ref();
    if bytes.len() < 2 { return Err(()); }
    Ok(Anchor { subject: Cow::Borrowed(&bytes[..1]), key: Cow::Borrowed(&bytes[1..]) })
}

struct Store {
    roots: Vec<Anchor<'static>>,
}

impl Store {
    fn add<'a>(&mut self, certs: impl IntoIterator<Item = Certificate<'a>>) {
        for certificate in certs {
            match parse(&certificate) {
                Ok(anchor) => self.roots.push(anchor.to_owned()),
                Err(()) => (),
            }
        }
    }
}

fn main() {
    let mut store = Store { roots: Vec::new() };
    {
        let bytes = [42u8, 19];
        store.add(vec![Certificate(Cow::Borrowed(&bytes[..]))]);
    }
    assert_eq!(store.roots[0].subject.as_ref(), &[42]);
    assert_eq!(store.roots[0].key.as_ref(), &[19]);
}
