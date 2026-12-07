use core::arch::x86_64::{
    __m128, __m128i, __m256, _MM_FROUND_CUR_DIRECTION, _MM_FROUND_TO_NEAREST_INT,
    _MM_FROUND_TO_NEG_INF, _MM_FROUND_TO_POS_INF, _MM_FROUND_TO_ZERO, _mm_cvtph_ps,
    _mm_cvtps_ph, _mm256_cvtph_ps, _mm256_cvtps_ph,
};
use core::mem::transmute;

#[target_feature(enable = "f16c")]
unsafe fn conversions() {
    let bits = std::hint::black_box([0x3c00u16, 0x8000, 0x0001, 0x7c00, 0xbc00, 0x0400, 0xfc00, 0x7e09]);
    let input: __m128i = transmute(bits);
    let narrow: [u32; 4] = transmute(_mm_cvtph_ps(input));
    let wide: [u32; 8] = transmute(_mm256_cvtph_ps(input));
    println!("{:?} {:?}", narrow, wide);

    let values = std::hint::black_box([1.00048828125f32, -1.00048828125, 0.0, -0.0, 65520.0, -65520.0, 0.00000003, f32::INFINITY]);
    let input: __m256 = transmute(values);
    let nearest: [u16; 8] = transmute(_mm256_cvtps_ph(input, _MM_FROUND_TO_NEAREST_INT));
    let down: [u16; 8] = transmute(_mm256_cvtps_ph::<_MM_FROUND_TO_NEG_INF>(input));
    let up: [u16; 8] = transmute(_mm256_cvtps_ph::<_MM_FROUND_TO_POS_INF>(input));
    println!("{:?} {:?} {:?}", nearest, down, up);

    let first: [f32; 4] = [values[0], values[1], values[2], values[3]];
    let input: __m128 = transmute(first);
    let truncate: [u16; 8] = transmute(_mm_cvtps_ph::<_MM_FROUND_TO_ZERO>(input));
    let current: [u16; 8] = transmute(_mm_cvtps_ph::<_MM_FROUND_CUR_DIRECTION>(input));
    println!("{:?} {:?}", truncate, current);
}

fn main() {
    unsafe { conversions(); }
}
