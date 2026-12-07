use core::arch::x86_64::*;

#[target_feature(enable = "sha,sse4.1")]
unsafe fn print(value: __m128i) {
    println!(
        "{:08x} {:08x} {:08x} {:08x}",
        _mm_extract_epi32::<0>(value) as u32,
        _mm_extract_epi32::<1>(value) as u32,
        _mm_extract_epi32::<2>(value) as u32,
        _mm_extract_epi32::<3>(value) as u32,
    );
}

#[target_feature(enable = "sha,sse4.1")]
unsafe fn run() {
    let first = _mm_set_epi32(0x12345678, i32::MIN, -1, 7);
    let second = _mm_set_epi32(-29, 0x76543210, 50, -765);
    let words = _mm_set_epi32(-4, 482, 0x31323334, -18);
    unsafe {
        print(_mm_sha256msg1_epu32(first, second));
        print(_mm_sha256msg1_epu32(second, first));
        print(_mm_sha256msg2_epu32(first, second));
        print(_mm_sha256msg2_epu32(second, first));
        let next = _mm_sha256rnds2_epu32(first, second, words);
        print(next);
        print(_mm_sha256rnds2_epu32(second, next, _mm_shuffle_epi32::<0x0e>(words)));
    }
}

fn main() {
    unsafe { run(); }
}
