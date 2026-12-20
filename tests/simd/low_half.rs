// `_mm_storel_epi64` / `_mm_loadl_epi64`: the low 64 bits of a 128-bit vector, stored alone or loaded into zeros (base64's
// engine/simd.rs, #265)
use std::arch::x86_64::*;
fn main() {
    unsafe {
        let a = _mm_set_epi64x(0x1122334455667788, 0x0102030405060708);
        let mut out = [0u8; 16];
        _mm_storel_epi64(out.as_mut_ptr() as *mut __m128i, a);
        println!("{:?}", out);
        let src: [u8; 16] = [9, 8, 7, 6, 5, 4, 3, 2, 1, 1, 1, 1, 1, 1, 1, 1];
        let b = _mm_loadl_epi64(src.as_ptr() as *const __m128i);
        let mut o2 = [0u8; 16];
        _mm_storeu_si128(o2.as_mut_ptr() as *mut __m128i, b);
        println!("{:?}", o2);
        let c = _mm_loadu_si64(src.as_ptr().add(1));
        _mm_storeu_si128(o2.as_mut_ptr() as *mut __m128i, c);
        println!("{:?}", o2);
    }
}
