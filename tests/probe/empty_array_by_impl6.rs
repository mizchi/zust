struct W<A, B, C>(A, B, C);
trait Tr {
    fn name(&self) -> &'static str;
}
impl<T> Tr for W<T, T, [u8; 0]> {
    fn name(&self) -> &'static str {
        "same"
    }
}
impl Tr for W<f64, u8, [u16; 0]> {
    fn name(&self) -> &'static str {
        "f64 u8"
    }
}
impl Tr for W<&&&&&&&&&&u8, &&&&&&&&&&u16, [u32; 0]> {
    fn name(&self) -> &'static str {
        "deep"
    }
}
fn f<X: Tr>(x: X) -> &'static str {
    x.name()
}
fn main() {
    // a float literal is no u8: only the second impl fits
    println!("{}", f(W(1.0, 1u8, [])));
    // an integer literal may be a u8, not an f64: only the first
    println!("{}", f(W(1, 1u8, [])));
    // ten references around a u8 and a u16 are not one type
    let (a, b) = (1u8, 2u16);
    println!("{}", f(W(&&&&&&&&&&a, &&&&&&&&&&b, [])));
}
