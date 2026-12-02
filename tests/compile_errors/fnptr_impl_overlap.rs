// A fn pointer type that implements the trait meets the blanket impl's bound: the impls overlap (E0119)
trait Imm { fn k() -> u32; }
impl<M> Imm for fn() -> M { fn k() -> u32 { 3 } }
impl<T: Imm> Imm for Option<T> { fn k() -> u32 { 1 + T::k() } }
impl<M> Imm for Option<fn() -> M> { fn k() -> u32 { 100 } }
fn main() { println!("{}", <Option<fn() -> u8> as Imm>::k()); }
