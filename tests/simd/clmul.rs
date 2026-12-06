use core::arch::x86_64::*;

#[target_feature(enable = "pclmulqdq,avx2,avx512f,vpclmulqdq")]
unsafe fn run() {
    let a = _mm_set_epi64x(-91, 0x0123_4567_89ab_cdef);
    let b = _mm_set_epi64x(i64::MIN, 0x6fed_cba9_7654_3210);
    for product in [
        _mm_clmulepi64_si128::<0x00>(a, b),
        _mm_clmulepi64_si128(a, b, 0x01),
        _mm_clmulepi64_si128::<0x10>(a, b),
        _mm_clmulepi64_si128::<0x11>(a, b),
        _mm_clmulepi64_si128::<0xee>(a, b),
    ] {
        println!("{:016x}:{:016x}", _mm_extract_epi64::<1>(product) as u64, _mm_extract_epi64::<0>(product) as u64);
    }

    let a = _mm256_set_epi64x(-3, 0x5555_5555_5555_5555, 77, i64::MIN);
    let b = _mm256_set_epi64x(0x1234_5678_9abc_def0, -1, 0x7fed_cba9_8765_4321, -37);
    let product = _mm256_clmulepi64_epi128::<0x10>(a, b);
    let mut res256 = [0u64; 4];
    unsafe { _mm256_storeu_si256(res256.as_mut_ptr().cast(), product); }
    println!("{:x?}", res256);

    let a = _mm512_set_epi64(-7, 163, 0, 255, i64::MIN, -450, 97, -1234);
    let b = _mm512_set_epi64(1, -1, 21, -222, -3, -17, -19, i64::MAX);
    let product = _mm512_clmulepi64_epi128(a, b, 0x11);
    let mut res512 = [0u64; 8];
    unsafe { _mm512_storeu_si512(res512.as_mut_ptr().cast(), product); }
    println!("{:x?}", res512);
}

fn main() {
    unsafe { run(); }
}
