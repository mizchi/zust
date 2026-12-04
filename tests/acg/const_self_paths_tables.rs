// Constants of the shapes zmij's tables have: `Self::f(..)` / `Self::C` / `Self { .. }` in an associated const fn and
// in an associated const (of a type with parameters too), an `if` as a value (an array's length, a repeat's), a
// local put into a call's arguments in a table's loop, and `unsigned_abs`.
struct Mem<const VALUE: u64> {}
impl<const VALUE: u64> Mem<VALUE> {
    const BASE: u64 = 20;
    const MORE: u64 = Self::BASE + 1;
    const fn new() -> Self {
        Self {}
    }
    const fn get(&self) -> u64 {
        VALUE
    }
}
const fn dec_exp(bin_exp: i32, regular: bool) -> i32 {
    const SIG: i32 = 315_653;
    (bin_exp * SIG - !regular as i32 * 131_072) >> 20
}
const fn shift(bin_exp: i32, dec: i32) -> u8 {
    (bin_exp - dec * 3 + 1) as u8
}
struct Shifts {
    data: [u8; if Self::ENABLE { 16 } else { 0 }],
}
impl Shifts {
    const ENABLE: bool = cfg!(not(opt_level = "s"));
    const EXTRA: usize = 6;
    const LEN: usize = if Self::ENABLE { 16 } else { 0 };
    const fn new() -> Self {
        let mut data = [0u8; if Self::ENABLE { 16 } else { 0 }];
        let mut raw = 0;
        while raw < data.len() && Self::ENABLE {
            let mut bin_exp = raw as i32 - 7;
            if raw == 0 {
                bin_exp += 1;
            }
            let d = dec_exp(bin_exp, true);
            data[raw] = shift(bin_exp, d + 1).wrapping_add(Self::EXTRA as u8);
            raw += 1;
        }
        Shifts { data }
    }
}
struct Strings {
    data: [u64; 12],
}
impl Strings {
    const MIN: i32 = -5;
    const fn new() -> Self {
        let mut data = [0u64; 12];
        let mut e = Self::MIN;
        while e <= 6 {
            let abs_e = e.unsigned_abs() as u64;
            let mut val = abs_e % 10 + b'0' as u64;
            if abs_e >= 3 {
                val = (val << 8) | (abs_e / 3 % 10 + b'0' as u64);
            }
            let len = 3 + (abs_e >= 3) as u64;
            data[(e - Self::MIN) as usize] = (len << 48) | (val << 16) | (if e >= 0 { b'+' as u64 } else { b'-' as u64 } << 8) | b'e' as u64;
            e += 1;
        }
        Self { data }
    }
}
struct Data {
    a: Mem<7>,
    b: u128,
    c: u64,
    shifts: Shifts,
    strings: Strings,
}
impl Data {
    const fn splat64(x: u64) -> u128 {
        ((x as u128) << 64) | x as u128
    }
    const fn splat32(x: u32) -> u128 {
        Self::splat64(((x as u64) << 32) | x as u64)
    }
    const fn splat16(x: u16) -> u128 {
        Self::splat32(((x as u32) << 16) | x as u32)
    }
    const fn low(x: u32) -> u64 {
        Self::splat32(x) as u64 + 1
    }
}
static DATA: Data = Data { a: Mem::new(), b: Data::splat16(((1u32 << 16) / 10 + 1) as u16), c: Data::low(100), shifts: Shifts::new(), strings: Strings::new() };
const A: u8 = (-128i8).unsigned_abs();
const B: u32 = (-5i32).unsigned_abs() + 1;
static C: [u8; (-3i64).unsigned_abs() as usize] = [7; 3];
fn main() {
    println!("{} {:x} {:x}", DATA.a.get(), DATA.b, DATA.c);
    println!("{} {}", Mem::<4>::BASE, Mem::<4>::MORE);
    println!("{} {:?}", Shifts::LEN, DATA.shifts.data);
    println!("{:x?}", DATA.strings.data);
    println!("{} {} {:?}", A, B, C);
}
