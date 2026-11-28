// an impl's repeated parameter against a binding known only in part: `W<Vec<_>, u8, [_; 0]>` does not fit
// `W<T, T, [u8; 0]>` (a Vec is no u8), so the other impl is the one
struct W<A, B, C>(A, B, C);
trait Tr { fn name(&self) -> &'static str; }
impl<T> Tr for W<T, T, [u8; 0]> { fn name(&self) -> &'static str { "same" } }
impl<E> Tr for W<Vec<E>, u8, [u16; 0]> { fn name(&self) -> &'static str { "vec u8" } }
fn f<X: Tr>(x: X) -> &'static str { x.name() }
fn main() {
    println!("{}", f(W(Vec::<i32>::new(), 1u8, [])));
    println!("{}", f(W(2u8, 1u8, [])));
}
