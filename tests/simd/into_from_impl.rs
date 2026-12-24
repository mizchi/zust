// `x.into()` into a SIMD vector by the program's `impl From<u32x4> for __m128i`, where an intrinsic's parameter
// takes it, and back by `impl From<__m128i> for u32x4` (curve25519-dalek's packed_simd wrappers, whose avx2
// backend writes `_mm256_blend_epi32(x.into(), y.into(), ..).into()`); of two wrappers, the receiver's impl.
mod simd {
    use core::arch::x86_64::*;

    #[allow(non_camel_case_types)]
    #[derive(Copy, Clone)]
    #[repr(transparent)]
    pub struct u32x4(__m128i);

    #[allow(non_camel_case_types)]
    #[derive(Copy, Clone)]
    #[repr(transparent)]
    pub struct u64x2(__m128i);

    impl From<u32x4> for __m128i {
        fn from(v: u32x4) -> __m128i {
            v.0
        }
    }

    impl From<__m128i> for u32x4 {
        fn from(v: __m128i) -> u32x4 {
            u32x4(v)
        }
    }

    impl From<u64x2> for __m128i {
        fn from(v: u64x2) -> __m128i {
            v.0
        }
    }

    impl From<__m128i> for u64x2 {
        fn from(v: __m128i) -> u64x2 {
            u64x2(v)
        }
    }

    impl u32x4 {
        pub fn splat(x: u32) -> u32x4 {
            unsafe { u32x4(_mm_set1_epi32(x as i32)) }
        }

        pub fn add(self, o: u32x4) -> u32x4 {
            unsafe { _mm_add_epi32(self.into(), o.into()).into() }
        }

        pub fn to_array(self) -> [u32; 4] {
            let mut out = [0u32; 4];
            unsafe { _mm_storeu_si128(out.as_mut_ptr() as *mut __m128i, self.into()) };
            out
        }
    }

    impl u64x2 {
        pub fn new(a: u64, b: u64) -> u64x2 {
            unsafe { u64x2(_mm_set_epi64x(b as i64, a as i64)) }
        }

        pub fn add(self, o: u64x2) -> u64x2 {
            unsafe { _mm_add_epi64(self.into(), o.into()).into() }
        }

        pub fn to_array(self) -> [u64; 2] {
            let mut out = [0u64; 2];
            unsafe { _mm_storeu_si128(out.as_mut_ptr() as *mut __m128i, self.into()) };
            out
        }
    }
}

fn main() {
    let a = simd::u32x4::splat(3).add(simd::u32x4::splat(4));
    println!("{:?}", a.to_array());
    let b = simd::u64x2::new(1, 1 << 40).add(simd::u64x2::new(2, 5));
    println!("{:?}", b.to_array());
}
