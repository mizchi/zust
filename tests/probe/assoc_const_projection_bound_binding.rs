// A const typed by a bare projection of an impl's parameter: a literal is of it only through a bound's binding
// (`C: O<M = u8>`); without one, `const N: C::M = 4u8;` is E0308 (rustc's tests/ui associated-type-bounds)
trait O { type M; const DEF: Self::M; }
trait U<A: O> { const N: A::M; const P: A::M; }
impl<D> O for D { type M = u8; const DEF: u8 = 3; }
impl<C: O<M = u8>> U<C> for u16 {
    const N: C::M = 4u8;
    const P: C::M = C::DEF;
}
fn main() { println!("{} {}", <u16 as U<u32>>::N, <u16 as U<u32>>::P); }
