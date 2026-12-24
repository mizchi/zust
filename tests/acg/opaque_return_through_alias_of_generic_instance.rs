use std::marker::PhantomData;
pub trait Enc {
    type Out;
    fn make() -> Self::Out;
}
pub struct Num;
impl Enc for Num {
    type Out = u32;
    fn make() -> u32 { 7 }
}
pub struct P<T: Enc> {
    _m: PhantomData<T>,
}
impl<T: Enc> P<T> {
    pub fn new() -> Self { P { _m: PhantomData } }
    pub fn out(&self) -> <T as Enc>::Out { T::make() }
}
pub type NumP = P<Num>;
fn shown() -> impl std::fmt::Debug {
    NumP::new().out()
}
fn main() {
    println!("{:?}", shown());
    let x = NumP::new().out() + 1;
    println!("{x}");
}
