// `x >> 2usize` among `impl Shr<i32>`, `Shr<u32>` and `Shr<usize>` for a reference (crypto-bigint's impl_shr): a
// literal with an integer suffix is no float literal, whatever `e` its `usize` / `isize` has
use std::ops::{Shl, Shr};

#[derive(Clone, Copy, Debug)]
pub struct Uint {
    pub limbs: [u64; 2],
}

macro_rules! impl_shifts {
    ($($shift:ty),+) => {
        $(
            impl Shr<$shift> for Uint {
                type Output = Uint;
                fn shr(self, shift: $shift) -> Uint {
                    let mut limbs = self.limbs;
                    for l in &mut limbs {
                        *l >>= shift;
                    }
                    Uint { limbs }
                }
            }
            impl Shr<$shift> for &Uint {
                type Output = Uint;
                fn shr(self, shift: $shift) -> Uint {
                    *self >> shift
                }
            }
            impl Shl<$shift> for &Uint {
                type Output = Uint;
                fn shl(self, shift: $shift) -> Uint {
                    let mut limbs = self.limbs;
                    for l in &mut limbs {
                        *l <<= shift;
                    }
                    Uint { limbs }
                }
            }
        )+
    };
}
impl_shifts!(i32, u32, usize, isize);

fn main() {
    let u = Uint { limbs: [12, 40] };
    println!("{:?} {:?}", &u >> 2usize, &u >> 1isize);
    println!("{:?} {:?}", u >> 3usize, &u >> 1u32);
    println!("{:?} {:?}", &u << 1usize, &u << 2isize);
}
