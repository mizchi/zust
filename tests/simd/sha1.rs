use core::arch::x86_64::*;

#[target_feature(enable = "sha,sse4.1")]
unsafe fn print(v: __m128i) {
    println!(
        "{:08x} {:08x} {:08x} {:08x}",
        _mm_extract_epi32::<0>(v) as u32,
        _mm_extract_epi32::<1>(v) as u32,
        _mm_extract_epi32::<2>(v) as u32,
        _mm_extract_epi32::<3>(v) as u32,
    );
}

#[target_feature(enable = "sha,sse4.1")]
unsafe fn run() {
    let a = _mm_set_epi32(-13, 0x12345678, -1, 0x76543210);
    let b = _mm_set_epi32(0x5a827999, i32::MIN, 101, -765);
    unsafe {
        print(_mm_sha1msg1_epu32(a, b));
        print(_mm_sha1msg2_epu32(a, b));
        print(_mm_sha1nexte_epu32(a, b));
        print(_mm_sha1rnds4_epu32::<0>(a, b));
        print(_mm_sha1rnds4_epu32(a, b, 1));
        print(_mm_sha1rnds4_epu32::<2>(a, b));
        print(_mm_sha1rnds4_epu32(a, b, 3));
    }
}

fn main() {
    unsafe { run(); }
}
