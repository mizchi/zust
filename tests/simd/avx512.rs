use core::arch::x86_64::*;

#[inline(never)]
#[target_feature(enable = "avx512f")]
unsafe fn xor_words(words: __m512i, mask: __m512i) -> __m512i {
    _mm512_xor_si512(words, mask)
}

#[inline(never)]
#[target_feature(enable = "avx512f")]
unsafe fn apply(f: unsafe fn(__m512i, __m512i) -> __m512i, words: __m512i, mask: __m512i) -> __m512i {
    unsafe { f(words, mask) }
}

#[target_feature(enable = "avx512f,sse4.1")]
unsafe fn run() {
    let words: [i64; 8] = [1, -2, 30, -40, 500, -600, 7000, -8000];
    let loaded = unsafe { _mm512_loadu_si512(words.as_ptr().cast()) };
    let mask = _mm512_set_epi64(0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa, 0x99, 0x88);
    let mixed = unsafe { xor_words(loaded, mask) };
    let mut output = [0i64; 8];
    unsafe { _mm512_storeu_si512(output.as_mut_ptr().cast(), mixed); }
    println!("{:?}", output);
    let combined = unsafe { apply(xor_words, mixed, loaded) };
    unsafe { _mm512_storeu_si512(output.as_mut_ptr().cast(), combined); }
    println!("{:?}", output);
    let part0 = _mm512_extracti32x4_epi32::<0>(combined);
    let part1 = _mm512_extracti32x4_epi32(combined, 1);
    let part2 = _mm512_extracti32x4_epi32::<2>(combined);
    let part3 = _mm512_extracti32x4_epi32(combined, 3);
    println!(
        "{} {} {} {}",
        _mm_extract_epi64::<0>(part0),
        _mm_extract_epi64::<1>(part1),
        _mm_extract_epi64::<0>(part2),
        _mm_extract_epi64::<1>(part3),
    );
    let widened = _mm512_castsi128_si512(part2);
    let roundtrip = _mm512_castsi512_si128(widened);
    println!("{} {}", _mm_extract_epi64::<0>(roundtrip), _mm_extract_epi64::<1>(roundtrip));
}

fn main() {
    unsafe { run(); }
}
