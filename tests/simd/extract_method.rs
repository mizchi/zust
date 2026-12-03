// A method on an intrinsic's result whose last argument is an immediate (`_mm256_extract_epi64(v, 0).to_bits()`)
#[cfg(target_arch = "x86_64")]
mod m {
    use core::arch::x86_64::*;
    pub trait I64 { fn to_bits(self) -> u64; }
    impl I64 for i64 { fn to_bits(self) -> u64 { self as u64 } }
    pub trait I32 { fn to_bits(self) -> u32; }
    impl I32 for i32 { fn to_bits(self) -> u32 { self as u32 } }
    pub unsafe fn f() -> (u64, u32, u32) {
        let v = _mm256_set1_epi64x(-5);
        let w = _mm_set1_epi32(-7);
        (_mm256_extract_epi64(v, 2).to_bits(), _mm_extract_epi32(w, 1).to_bits(), _mm256_movemask_epi8(v).to_bits())
    }
}
fn main() { unsafe { println!("{:?}", m::f()); } }
