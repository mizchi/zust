// `Self::Output` in an `impl IndexMut<X>` is its `impl Index<X>`'s, not another `Index<Y>`'s of the type
use std::ops::{Index, IndexMut};
struct U0;
struct U1;
struct P<A, B>(A, B);
impl<A, B> Index<U0> for P<A, B> { type Output = A; fn index(&self, _: U0) -> &A { &self.0 } }
impl<A, B> Index<U1> for P<A, B> { type Output = B; fn index(&self, _: U1) -> &B { &self.1 } }
impl<A, B> IndexMut<U0> for P<A, B> { fn index_mut(&mut self, _: U0) -> &mut Self::Output { &mut self.0 } }
impl<A, B> IndexMut<U1> for P<A, B> { fn index_mut(&mut self, _: U1) -> &mut Self::Output { &mut self.1 } }
fn main() {
    let mut p = P(1u8, "x");
    p[U0] += 2;
    p[U1] = "y";
    println!("{} {}", p[U0], p[U1]);
}
