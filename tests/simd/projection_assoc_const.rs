// `V::Half::BYTES` of `type Half = __m128i`: the vector impl's const (aho-corasick's teddy)
use core::arch::x86_64::*;
trait Vector: Copy { const BYTES: usize; }
trait FatVector: Vector { type Half: Vector; }
impl Vector for __m128i { const BYTES: usize = 16; }
impl Vector for __m256i { const BYTES: usize = 32; }
impl FatVector for __m256i { type Half = __m128i; }
struct Fat<V, const BYTES: usize> { v: Option<V> }
impl<V: FatVector, const BYTES: usize> Fat<V, BYTES> {
    fn new() -> Fat<V, BYTES> { assert!(1 <= BYTES && BYTES <= 4); Fat { v: None } }
    fn minimum_len(&self) -> usize { V::Half::BYTES + (BYTES - 1) }
}
fn main() {
    let f = Fat::<__m256i, 2>::new();
    let g: Fat<__m256i, 3> = Fat::new();
    println!("{} {} {}", f.minimum_len(), g.minimum_len(), f.v.is_none());
}
