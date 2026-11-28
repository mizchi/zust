// a chain of bounds each of which picks its impl only once the next one has: `Lk` of `W<C<a>, C<b>>` has two impls
// (both arrays of u8, both of u16), so a is known only when b is; `Base` of the last C has one impl (u8). Written
// with the base last (every link waits a pass for the one after it) and first
#[derive(Clone, Copy)]
struct C<T>(T);
struct W<A, B>(A, B);
trait Lk { fn n(&self) -> usize; }
impl Lk for W<C<[u8; 0]>, C<[u8; 0]>> { fn n(&self) -> usize { 8 } }
impl Lk for W<C<[u16; 0]>, C<[u16; 0]>> { fn n(&self) -> usize { 16 } }
trait Base { fn n(&self) -> usize; }
impl Base for C<[u8; 0]> { fn n(&self) -> usize { 1 } }
fn lk<X: Lk>(x: X) -> usize { x.n() }
fn base<X: Base>(x: X) -> usize { x.n() }
fn main() {
    let (a0, a1, a2, a3, a4, a5) = (C([]), C([]), C([]), C([]), C([]), C([]));
    let s = lk(W(a0, a1)) + lk(W(a1, a2)) + lk(W(a2, a3)) + lk(W(a3, a4)) + lk(W(a4, a5)) + base(a5);
    println!("{}", s);
    let (b0, b1, b2, b3, b4, b5) = (C([]), C([]), C([]), C([]), C([]), C([]));
    let t = base(b5) + lk(W(b4, b5)) + lk(W(b3, b4)) + lk(W(b2, b3)) + lk(W(b1, b2)) + lk(W(b0, b1));
    println!("{}", t);
}
