// `use crate::char;` and `char::MAX`: the module does not define MAX, so it is the primitive's (proptest's string.rs).
// And std's modules named like the primitives in a static, `std::u8::MAX`.
#![allow(deprecated)]
use std::ops::RangeInclusive;

pub mod char {
    pub fn any() -> u32 {
        5
    }
}

pub mod u16 {
    pub const MAX: u8 = 7;
    pub const fn min_value() -> &'static str {
        "own"
    }
}

mod string {
    use super::RangeInclusive;
    use crate::char;
    use crate::u16;

    pub static RANGES: &[RangeInclusive<char>] = &['\x00'..='\x09', '\x0B'..=char::MAX];
    pub const LAST: char = char::MAX;

    pub fn f() -> (u32, char, Option<char>) {
        (char::any(), char::REPLACEMENT_CHARACTER, char::from_u32(0x41))
    }

    pub fn own() -> (u8, &'static str, u16) {
        (u16::MAX, u16::min_value(), u16::from_str_radix("1f", 16).unwrap())
    }
}

static C: char = std::char::MAX;
static U: [u8; 2] = [std::u8::MAX, core::u8::MIN];
static T: (char, u32) = (core::char::REPLACEMENT_CHARACTER, std::u32::MAX);
static F: [f32; 2] = [std::f32::MAX, core::f32::EPSILON];
static R: &[RangeInclusive<char>] = &['a'..=std::char::MAX];
static S: u32 = std::u8::MAX as u32 + 1;

fn main() {
    println!(
        "{:?} {:?} {:?} {:?}",
        string::RANGES,
        string::LAST,
        string::f(),
        string::own()
    );
    println!("{:?} {:?} {:?} {:?} {:?} {}", C, U, T, F, R, S);
}
