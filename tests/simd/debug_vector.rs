// `{:?}` of a core::arch vector, alone and as a field or a payload (memchr's `#[derive(Debug)] struct One<V> { v: V }`
// of an `__m128i` / `__m256i`): std's Debug of the integer form, its 64-bit lanes.
use std::arch::x86_64::*;
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
struct One<V> {
    s: u8,
    v: V,
}
#[target_feature(enable = "avx2")]
unsafe fn wide() {
    let w = _mm256_set_epi64x(4, -3, 2, 1);
    println!("{:?}", w);
    println!("{:?}", One { s: 2, v: w });
    println!("{:#?}", Some(w));
}
fn main() {
    unsafe {
        let v = _mm_set1_epi8(1);
        println!("{:?}", v);
        println!("{:?}", One { s: 1, v });
        println!("{:#?}", One { s: 1, v });
        let n = _mm_set_epi64x(-1, 5);
        println!("{:?}", Some(n));
        println!("{:?}", [n, v]);
        wide();
    }
}
