#[derive(Clone, Copy)]
struct Length(u8);
struct Header(Length);
impl Header { fn length(&self) -> Length { self.0 } }
struct RangeError;
impl TryFrom<Length> for usize {
    type Error = RangeError;
    fn try_from(length: Length) -> Result<Self, Self::Error> {
        if length.0 <= 3 { Ok(length.0 as usize) } else { Err(RangeError) }
    }
}
fn head<const N: usize>(header: Header) -> Result<usize, RangeError> {
    let mut bytes = [0u8; N];
    let part = bytes.get_mut(..header.length().try_into()?).ok_or_else(|| RangeError)?;
    let len = part.len();
    debug_assert_eq!(len, header.length().try_into()?);
    Ok(len)
}
fn main() {
    assert_eq!(head::<3>(Header(Length(1))).ok(), Some(1));
    assert!(head::<3>(Header(Length(5))).is_err());
}
