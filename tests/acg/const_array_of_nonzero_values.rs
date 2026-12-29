// A const fn that fills an array of NonZero integers in a loop, through MaybeUninit and a transmute (rav1e's
// `nonzero_checked`) or as they are.
use std::mem::{MaybeUninit, transmute};
use std::num::{NonZeroU8, NonZeroU16};

const N: usize = 4;

const fn nonzero_checked(raw: [u16; N]) -> [NonZeroU16; N] {
    // SAFETY: every element is written before the array is read
    unsafe {
        let mut nonzero = [MaybeUninit::uninit(); N];
        let mut i = 0;
        while i < N {
            let _ = if raw[i] == 0 { [(); 0][i] } else { () };
            nonzero[i] = MaybeUninit::new(NonZeroU16::new_unchecked(raw[i]));
            i += 1;
        }
        transmute(nonzero)
    }
}

const fn doubled(raw: [u8; 3]) -> [NonZeroU8; 3] {
    let mut r = [unsafe { NonZeroU8::new_unchecked(1) }; 3];
    let mut i = 0;
    while i < 3 {
        r[i] = unsafe { NonZeroU8::new_unchecked(raw[i] * 2) };
        i += 1;
    }
    r
}

const RAW: [u16; N] = [4, 8, 300, 65535];
static TABLE: [NonZeroU16; N] = nonzero_checked(RAW);
static ONES: [NonZeroU8; 3] = doubled([1, 2, 100]);

fn main() {
    println!("{:?} {:?}", TABLE, ONES);
    println!("{}", TABLE.iter().map(|x| x.get() as u32).sum::<u32>());
    println!("{}", std::mem::size_of_val(&TABLE));
}
