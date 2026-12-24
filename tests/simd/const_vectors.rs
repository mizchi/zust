// Vectors in constants and statics: `transmute::<[u32; 8], __m256i>([..])` in a const fn, and a const fn of no
// parameters whose const parameter a turbofish gives (curve25519-dalek's avx2 backend: `u32x8::new_const(..)` and
// `u32x8::splat_const::<0>()` in its `static BASEPOINT_ODD_LOOKUP_TABLE`), through arrays and structs of them
use core::arch::x86_64::*;

#[allow(non_camel_case_types)]
#[derive(Copy, Clone)]
#[repr(transparent)]
pub struct u32x4(__m128i);

#[allow(non_camel_case_types)]
#[derive(Copy, Clone)]
#[repr(transparent)]
pub struct u32x8(__m256i);

impl u32x4 {
    pub const fn new_const(a: u32, b: u32, c: u32, d: u32) -> Self {
        unsafe { Self(core::mem::transmute::<[u32; 4], __m128i>([a, b, c, d])) }
    }
    pub const fn splat_const<const N: u32>() -> Self {
        Self::new_const(N, N, N, N)
    }
    pub fn to_array(self) -> [u32; 4] {
        unsafe { core::mem::transmute::<__m128i, [u32; 4]>(self.0) }
    }
}

impl u32x8 {
    #[allow(clippy::too_many_arguments)]
    pub const fn new_const(x0: u32, x1: u32, x2: u32, x3: u32, x4: u32, x5: u32, x6: u32, x7: u32) -> Self {
        unsafe { Self(core::mem::transmute::<[u32; 8], __m256i>([x0, x1, x2, x3, x4, x5, x6, x7])) }
    }
    pub const fn splat_const<const N: u32>() -> Self {
        Self::new_const(N, N, N, N, N, N, N, N)
    }
    pub fn to_array(self) -> [u32; 8] {
        unsafe { core::mem::transmute::<__m256i, [u32; 8]>(self.0) }
    }
}

#[derive(Copy, Clone)]
pub struct Fe(pub [u32x4; 2]);

#[derive(Copy, Clone)]
pub struct Wide(pub [u32x8; 2]);

pub static TABLE: [Fe; 2] = [
    Fe([u32x4::new_const(1, 2, 3, 4), u32x4::splat_const::<9>()]),
    Fe([u32x4::new_const(5, 6, 7, 8), u32x4::new_const(0, u32::MAX, 0, 1 << 31)]),
];
pub const ONE: u32x4 = u32x4::splat_const::<1>();
pub static WIDE: Wide = Wide([u32x8::new_const(1, 2, 3, 4, 5, 6, 7, 8), u32x8::splat_const::<0>()]);
pub static NINES: [u32x8; 1] = [u32x8::splat_const::<99>()];

fn main() {
    for fe in &TABLE {
        println!("{:?} {:?}", fe.0[0].to_array(), fe.0[1].to_array());
    }
    println!("{:?}", ONE.to_array());
    println!("{:?} {:?}", WIDE.0[0].to_array(), WIDE.0[1].to_array());
    println!("{:?}", NINES[0].to_array());
}
