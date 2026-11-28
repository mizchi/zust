// an impl's repeated parameter one type across all its uses: three of them (`W<T, T, T, [u8; 0]>` does not fit
// `W<u8, u8, u16, [_; 0]>`) and one inside a known type (`V<Vec<T>, T, ..>` does not fit `V<Vec<u8>, u16, ..>`)
struct W<A, B, C, D>(A, B, C, D);
trait Tr { fn name(&self) -> &'static str; }
impl<T> Tr for W<T, T, T, [u8; 0]> { fn name(&self) -> &'static str { "same" } }
impl Tr for W<u8, u8, u16, [u16; 0]> { fn name(&self) -> &'static str { "u8 u8 u16" } }
struct V<A, B, C>(A, B, C);
impl<T> Tr for V<Vec<T>, T, [u8; 0]> { fn name(&self) -> &'static str { "vec same" } }
impl Tr for V<Vec<u8>, u16, [u16; 0]> { fn name(&self) -> &'static str { "vec u8 u16" } }
fn f<X: Tr>(x: X) -> &'static str { x.name() }
fn main() {
    println!("{}", f(W(1u8, 1u8, 2u16, [])));
    println!("{}", f(W(1u8, 1u8, 1u8, [])));
    println!("{}", f(V(vec![1u8], 2u16, [])));
    println!("{}", f(V(vec![1u8], 1u8, [])));
}
