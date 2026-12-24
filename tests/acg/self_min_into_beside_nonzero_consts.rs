// `Self::MIN.into()` in a trait impl for an integer (clap_builder's `impl ValueParserFactory for u8`), in a program
// whose prelude has NonZero, whose `MIN` / `MAX` are constants of the same names: the integer's, so the conversion
// takes `From<u8> for i64`, not `From<NonZero<i64>>`
use std::num::NonZeroUsize;

trait Range {
    fn range() -> (i64, i64, u32);
}
impl Range for u8 {
    fn range() -> (i64, i64, u32) {
        let start: i64 = Self::MIN.into();
        let end: i64 = Self::MAX.into();
        (start, end, Self::BITS)
    }
}
impl Range for i16 {
    fn range() -> (i64, i64, u32) {
        (i64::from(Self::MIN), Self::MAX.into(), Self::BITS)
    }
}

fn main() {
    let n = NonZeroUsize::new(3).map(|x| x.get()).unwrap_or(1);
    println!("{:?} {:?} {}", <u8 as Range>::range(), <i16 as Range>::range(), n);
}
