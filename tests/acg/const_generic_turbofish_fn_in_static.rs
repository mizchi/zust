// A static (or const) initialized by a const fn of no parameters whose const parameters a turbofish gives,
// `W::splat_const::<9>()` (curve25519-dalek's `u32x8::splat_const::<0>()` of its avx2 constant tables): its
// body with the parameters put in, not a constructor's (which left the fields zero)
#[derive(Copy, Clone, Debug)]
pub struct W([u32; 4]);

impl W {
    pub const fn new_const(a: u32, b: u32, c: u32, d: u32) -> Self {
        Self([a, b, c, d])
    }
    pub const fn splat_const<const N: u32>() -> Self {
        Self::new_const(N, N, N, N)
    }
    pub const fn splat_lit<const N: u32>() -> Self {
        Self([N, N, N, N])
    }
    pub const fn splat_let<const N: u32>() -> Self {
        let n = N + 1;
        Self::new_const(n, N, n, N)
    }
    pub const fn ramp<const A: u8, const B: usize>() -> Self {
        Self::new_const(A as u32, B as u32, (A as u32) * 2, (B as u32) * 2)
    }
}

pub static NINE: W = W::splat_const::<9>();
pub static LIT: W = W::splat_lit::<4>();
pub static LET: W = W::splat_let::<6>();
pub static RAMP: W = W::ramp::<3, 10>();
pub static TABLE: [W; 3] = [W::splat_const::<1>(), W::new_const(5, 6, 7, 8), W::splat_lit::<{ u32::MAX }>()];
pub const ZERO: W = W::splat_const::<0>();

fn main() {
    println!("{:?} {:?} {:?} {:?}", NINE, LIT, LET, RAMP);
    println!("{:?} {:?}", TABLE, ZERO);
    println!("{:?}", W::splat_const::<7>());
}
