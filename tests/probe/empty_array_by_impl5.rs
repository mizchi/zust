struct W<A, B, C>(A, B, C);
trait Tr {
    fn name(&self) -> &'static str;
}
impl<T> Tr for W<T, T, [u8; 0]> {
    fn name(&self) -> &'static str {
        "same"
    }
}
impl Tr for W<Vec<(u8, i64)>, Vec<(u16, i64)>, [u16; 0]> {
    fn name(&self) -> &'static str {
        "u8 u16"
    }
}
fn f<X: Tr>(x: X) -> &'static str {
    x.name()
}
fn main() {
    let mut a = Vec::new();
    let mut b = Vec::new();
    let e = Default::default();
    a.push((1u8, e));
    b.push((2u16, e));
    println!("{}", f(W(a, b, [])));
    let n = e;
    println!("{}", n);
    println!("{}", f(W(3u8, 4u8, [])));
}
