// `T::parse(self)` with T = a type that has an inherent `parse(input, allow_plus)` beside its Parse impl: the
// bound's, as rustc resolves it in the generic body (syn's ty.rs ReturnType)
pub struct Stream {
    v: u8,
}
pub trait Parse: Sized {
    fn parse(input: &Stream) -> Result<Self, String>;
}
#[derive(Debug)]
pub enum ReturnType {
    Default,
    Type(u8, bool),
}
impl ReturnType {
    pub fn parse(input: &Stream, allow_plus: bool) -> Result<ReturnType, String> {
        if input.v == 0 { Ok(ReturnType::Default) } else { Ok(ReturnType::Type(input.v, allow_plus)) }
    }
}
impl Parse for ReturnType {
    fn parse(input: &Stream) -> Result<Self, String> {
        ReturnType::parse(input, true)
    }
}
impl Stream {
    pub fn parse<T: Parse>(&self) -> Result<T, String> {
        T::parse(self)
    }
}
fn main() {
    let s = Stream { v: 3 };
    let r: ReturnType = s.parse().unwrap();
    let q = <ReturnType as Parse>::parse(&Stream { v: 0 });
    println!("{:?} {:?} {:?}", r, q, ReturnType::parse(&s, false));
}
