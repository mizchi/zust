// `Alias { .. }.try_into()` of an alias to an instance of a generic struct: the conversion of the instance
// (rsa's `SubjectPublicKeyInfoRef { .. }.try_into()`), not the target's other one
#[derive(Debug)]
pub struct Document(Vec<u8>);

#[derive(Debug)]
pub struct Error;

pub struct BitRef<'a>(&'a [u8]);

impl TryFrom<&[u8]> for Document {
    type Error = Error;
    fn try_from(bytes: &[u8]) -> Result<Self, Error> {
        Ok(Document(bytes.to_vec()))
    }
}

pub struct Info<P, K> {
    p: P,
    k: K,
}

pub type InfoRef<'a> = Info<u8, BitRef<'a>>;
pub type Plain = Info<u8, u16>;

impl<'a> TryFrom<Info<u8, BitRef<'a>>> for Document {
    type Error = Error;
    fn try_from(info: Info<u8, BitRef<'a>>) -> Result<Self, Error> {
        let mut v = vec![info.p];
        v.extend_from_slice(info.k.0);
        Ok(Document(v))
    }
}

impl TryFrom<Info<u8, u16>> for Document {
    type Error = Error;
    fn try_from(info: Info<u8, u16>) -> Result<Self, Error> {
        Ok(Document(vec![info.p, info.k as u8]))
    }
}

fn encode(k: &[u8]) -> Result<Document, Error> {
    InfoRef { p: 1, k: BitRef(k) }.try_into()
}

fn plain() -> Result<Document, Error> {
    Plain { p: 4, k: 5 }.try_into()
}

fn main() {
    println!("{:?}", encode(&[2, 3]).unwrap());
    println!("{:?}", plain().unwrap());
    let bytes: &[u8] = &[6];
    let d: Document = bytes.try_into().unwrap();
    println!("{:?}", d);
}
