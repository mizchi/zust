use std::convert::Infallible;
use std::num::TryFromIntError;
use std::char::CharTryFromError;
trait Narrow: Sized {
    type Error;
    fn convert_code(value: u32) -> Result<Self, Self::Error>;
}
impl Narrow for u8 {
    type Error = TryFromIntError;
    fn convert_code(value: u32) -> Result<Self, Self::Error> { Self::try_from(value) }
}
impl Narrow for u32 {
    type Error = Infallible;
    fn convert_code(value: u32) -> Result<Self, Self::Error> { Self::try_from(value) }
}
impl Narrow for char {
    type Error = CharTryFromError;
    fn convert_code(value: u32) -> Result<Self, Self::Error> { Self::try_from(value) }
}
fn main() {
    println!("{} {} {}", u8::convert_code(300).is_err(), u32::convert_code(31).unwrap(), char::convert_code(65).unwrap());
}
