struct Wrapped([u8; 1]);
impl AsRef<[u8]> for Wrapped {
    fn as_ref(&self) -> &[u8] { &self.0[..] }
}
struct Raw<B>(B);
struct Decoded(u8);
struct Invalid;
impl<B: AsRef<[u8]>> TryFrom<&Raw<B>> for Decoded {
    type Error = Invalid;
    fn try_from(raw: &Raw<B>) -> Result<Self, Self::Error> {
        Ok(Decoded(raw.0.as_ref()[0]))
    }
}
impl<B: AsRef<[u8]>> TryFrom<Raw<B>> for Decoded {
    type Error = Invalid;
    fn try_from(raw: Raw<B>) -> Result<Self, Self::Error> {
        Self::try_from(&raw)
    }
}
fn checked<B: TryInto<Decoded>>(raw: B) -> u8 {
    match raw.try_into() {
        Ok(decoded) => decoded.0,
        Err(_) => 0,
    }
}
fn main() {
    let bytes: &[u8] = &[7u8];
    let raw = Raw(bytes);
    assert_eq!(checked(&raw), 7);
    assert_eq!(checked(raw), 7);
    let custom = Raw(Wrapped([9u8]));
    assert_eq!(checked(&custom), 9);
    assert_eq!(checked(custom), 9);
}
