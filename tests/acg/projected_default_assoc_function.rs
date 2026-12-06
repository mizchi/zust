trait Wire: Sized + 'static {
    fn read(bytes: &[u8]) -> Result<&[Self], ()>;
    fn decode(bytes: &[u8]) -> Result<&[Self], ()> { Self::read(bytes) }
}
trait Repr { type Wire: Wire; }
impl Wire for u8 { fn read(bytes: &[u8]) -> Result<&[Self], ()> { Ok(bytes) } }
impl Repr for u16 { type Wire = u8; }
struct Wrapped<'a, T: Repr> { bytes: &'a [T::Wire] }
impl<'a, T: Repr> Wrapped<'a, T> {
    pub fn parse(data: &'a [u8]) -> Result<Self, ()> {
        let bytes: &'a [T::Wire] = T::Wire::decode(data)?;
        Ok(Self { bytes })
    }
}
fn main() {
    println!("{}", Wrapped::<u16>::parse(&[31]).unwrap().bytes[0]);
}
