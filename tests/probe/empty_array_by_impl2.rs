// the one impl a bound picks, with an impl's repeated parameter one type (`W<T, T, [u8; 0]>` does not fit
// `W<u8, u16, [_; 0]>`), bounds in either order, and assert_eq! of a parenthesized range index
struct W<A, B, C>(A, B, C);
trait Tr { fn name(&self) -> &'static str; }
impl<T> Tr for W<T, T, [u8; 0]> { fn name(&self) -> &'static str { "same" } }
impl Tr for W<u8, u16, [u16; 0]> { fn name(&self) -> &'static str { "u8 u16" } }
fn f<X: Tr>(x: X) -> &'static str { x.name() }
fn main() {
    println!("{}", f(W(1u8, 2u16, [])));
    println!("{}", f(W(1u8, 1u8, [])));
    let a = [1u8; 2]; let b = [1u8, 1, 3];
    assert_eq!(a, (b[..2]));
    assert_ne!((a), ((b[1..])));
    println!("ok");
}
