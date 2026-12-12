use std::num::Wrapping;
use std::ops::{Add, BitAnd, BitOr, Not};

fn bit_select<W: Copy + BitAnd<Output = W> + BitOr<Output = W> + Not<Output = W>>(
    mask: W, yes: W, no: W,
) -> W {
    (mask & yes) | (!mask & no)
}

fn main() {
    let x = Wrapping(0b1100u32);
    let y = Wrapping(0b1010u32);
    assert_eq!(bit_select(x, y, Wrapping(0b0101)).0, 0b1001);
    assert_eq!(bit_select(Wrapping(0u64), Wrapping(0u64), Wrapping(u64::MAX)).0, u64::MAX);
    assert_eq!((!Wrapping(0i8)).0, -1);
    let high = Wrapping(u32::MAX);
    let one = Wrapping(1u32);
    assert_eq!((high + &one).0, 0);
    assert_eq!((&high + one).0, 0);
    assert_eq!((&high + &one).0, 0);
    assert_eq!(<Wrapping<u32> as Add<&Wrapping<u32>>>::add(high, &one).0, 0);
}
