use std::arch::x86_64::*;

fn main() {
    unsafe {
        let src = [0i32, 1, 2, 3, 4, 5, 6, 7];
        let v = _mm256_loadu_si256(src.as_ptr() as *const __m256i);
        let mut out = [-1i32; 12];
        let hi = out.as_mut_ptr().add(1) as *mut __m128i;
        let lo = out.as_mut_ptr().add(7) as *mut __m128i;
        _mm256_storeu2_m128i(hi, lo, v);
        println!("{:?}", out);
        let swapped = _mm256_loadu2_m128i(lo, hi);
        let mut dst = [0i32; 8];
        _mm256_storeu_si256(dst.as_mut_ptr() as *mut __m256i, swapped);
        println!("{:?}", dst);
    }
}
