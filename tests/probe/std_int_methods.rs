// std's integer methods that prelude_int.rs.in writes for each integer type, and Saturating's and Wrapping's
use std::num::{Saturating, Wrapping};

fn main() {
    // the bits
    println!("{:?} {:?} {:?}", 12u8.highest_one(), 0i32.highest_one(), (-1i64).highest_one());
    println!("{:?} {:?} {:?}", 12u16.lowest_one(), 0u128.lowest_one(), i128::MIN.lowest_one());
    println!("{} {} {}", (-8i8).isolate_highest_one(), 0u32.isolate_highest_one(), 12usize.isolate_lowest_one());
    println!("{} {} {}", 10u32.bit_width(), 0u8.bit_width(), u128::MAX.bit_width());

    // strict arithmetic, where it does not overflow
    println!("{} {} {} {}", 5i32.strict_add(3), 7u8.strict_mul(3), 9u64.strict_sub(4), 2i16.strict_pow(10));
    println!("{} {} {} {}", (-7i64).strict_div_euclid(2), 9u16.strict_rem_euclid(4), 17i8.strict_div(5), 17i8.strict_rem(5));
    println!("{} {} {} {}", (-5i32).strict_neg(), 0u8.strict_neg(), (-5i32).strict_abs(), 1u32.strict_shl(31));
    println!("{} {} {}", 128u8.strict_shr(7), (-3i32).strict_add_unsigned(10), 3u8.strict_add_signed(-2));
    println!("{} {}", 10i8.strict_sub_unsigned(20), 200u8.strict_sub_signed(-50));

    // shifts by the bits or more
    println!("{} {} {} {}", 1u8.unbounded_shl(9), 1u8.unbounded_shl(7), (-16i32).unbounded_shr(40), 255u8.unbounded_shr(3));
    println!("{} {}", unsafe { 3u8.unchecked_shl(2) }, unsafe { (-8i32).unchecked_shr(1) });
    println!("{}", unsafe { 5i16.unchecked_neg() });

    // mixed signedness
    println!("{:?} {:?}", (-3i32).overflowing_add_unsigned(10), 100i8.overflowing_add_unsigned(100));
    println!("{:?} {:?}", 100i8.overflowing_sub_unsigned(250), (-100i8).overflowing_sub_unsigned(28));
    println!("{} {}", 100i8.saturating_add_unsigned(200), (-100i8).saturating_sub_unsigned(200));
    println!("{:?} {:?} {:?}", 5u8.overflowing_add_signed(-6), 250u8.overflowing_sub_signed(-10), 10u32.checked_sub_signed(-5));
    println!("{} {} {}", 3u8.saturating_sub_signed(5), 250u8.saturating_sub_signed(-128), 3u8.wrapping_sub_signed(5));
    println!("{:?} {:?} {:?}", 3u8.checked_signed_diff(250), 250u8.checked_signed_diff(200), 200u8.checked_signed_diff(250));

    // carries
    println!("{:?} {:?} {:?}", 250u8.carrying_add(10, true), 5u8.borrowing_sub(6, false), 6u8.borrowing_sub(5, true));
    println!("{:?} {:?}", 200u8.carrying_mul(200, 7), u64::MAX.carrying_mul_add(u64::MAX, u64::MAX, u64::MAX));
    println!("{:?}", u128::MAX.carrying_mul(u128::MAX, u128::MAX));
    println!("{:?}", (1u128 << 64).carrying_mul_add(1 << 64, 3, 4));

    // the 128-bit ones the code generator leaves to these
    println!("{} {} {}", 10u128.div_ceil(3), 9u128.div_ceil(3), (-7i128).wrapping_div_euclid(2));
    println!("{:?} {:?} {}", i128::MIN.overflowing_div_euclid(-1), (-7i128).overflowing_rem_euclid(2), 7u128.wrapping_rem_euclid(4));

    // a path to one
    println!("{} {}", i32::strict_add(1, 2), u8::bit_width(5));

    // Saturating
    let s = Saturating(-100i8);
    println!("{} {} {} {}", s.abs(), s.signum(), s.is_negative(), Saturating(0i8).is_positive());
    println!("{} {} {}", Saturating::<u8>::MAX, Saturating::<i16>::MIN, Saturating::<u64>::BITS);
    println!("{} {} {} {}", s.count_ones(), s.count_zeros(), Saturating(1u32).leading_zeros(), Saturating(8u32).trailing_zeros());
    println!("{} {} {}", Saturating(3u8).pow(9), Saturating(-3i8).pow(5), Saturating(0x12u8).rotate_left(4));
    println!("{} {} {}", Saturating(0x1234u16).swap_bytes(), Saturating(1u8).reverse_bits(), Saturating(16u32).is_power_of_two());
    println!("{}", Saturating::<u16>::from_be(Saturating(0x1234u16).to_be()));
    println!("{} {} {}", Saturating(12u8) & Saturating(10u8), Saturating(12u8) | Saturating(3u8), !Saturating(0u8));
    let mut b = Saturating(0b1100u8);
    b &= Saturating(0b0110);
    b |= Saturating(1);
    b ^= Saturating(0b1000);
    println!("{}", b);

    // Wrapping
    println!("{} {}", Wrapping(1u8).reverse_bits(), Wrapping(6u16).reverse_bits());
    let mut w = Wrapping(0b1010u8);
    w &= Wrapping(0b0110);
    w |= Wrapping(0b0001);
    println!("{}", w);
}
