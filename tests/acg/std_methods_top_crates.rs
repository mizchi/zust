// std methods and paths the top crates call that zustc did not find (#256): an integer method after `unsigned_abs`
// (time-core), `Result<&T, E>::copied` / `cloned` (anstyle-parse), `io::Error::kind` and `io::ErrorKind` (errno), and
// a trait's default fn without self called through a primitive, `f64::m(a, b)` (minimal-lexical)
use std::io;

fn is_leap(year: i32) -> bool {
    year.unsigned_abs().wrapping_mul(0x20003D7) & 0x6007C0F <= 0x7C00
}

static STATES: [u8; 3] = [10, 20, 30];

fn state(raw: u8) -> Result<u8, u8> {
    STATES.get(raw as usize).ok_or(raw).copied()
}

fn name(raw: u8) -> Result<String, u8> {
    let names = [String::from("a"), String::from("b")];
    names.get(raw as usize).ok_or(raw).cloned()
}

mod num {
    pub trait Float: Sized + Copy {
        fn to_bits(self) -> u64;
        unsafe fn int_pow_fast_path(exponent: usize, radix: u32) -> u64 {
            (radix as u64).pow(exponent as u32)
        }
    }
    impl Float for f64 {
        fn to_bits(self) -> u64 {
            f64::to_bits(self)
        }
    }
    impl Float for f32 {
        fn to_bits(self) -> u64 {
            f32::to_bits(self) as u64
        }
    }
}

mod bigint {
    use crate::num::Float;
    pub fn small_power(exp: u32) -> u64 {
        unsafe { f64::int_pow_fast_path(exp as usize, 5) + f32::int_pow_fast_path(2, 10) }
    }
}

// (a trait default without self of a builtin's name: `i32::abs(x)` is still i32's)
trait OtherAbs {
    fn abs(x: i32) -> i32 {
        x + 99
    }
}
impl OtherAbs for i32 {}

fn main() {
    println!("{} {}", i32::abs(-3), <i32 as OtherAbs>::abs(1));
    println!("{:?} {:?}", io::Error::from_raw_os_error(40).kind(), io::Error::from_raw_os_error(95).kind());
    println!("{} {} {}", is_leap(2024), is_leap(2023), (-7i64).unsigned_abs().wrapping_add(1));
    println!("{:?} {:?} {:?} {:?}", state(1), state(9), name(0), name(5));
    let e = io::Error::from_raw_os_error(2);
    let k: io::ErrorKind = e.kind();
    println!("{:?} {} {:?}", k, k == io::ErrorKind::NotFound, io::Error::from_raw_os_error(13).kind());
    match io::Error::from_raw_os_error(111).kind() {
        io::ErrorKind::ConnectionRefused => println!("refused"),
        other => println!("{:?}", other),
    }
    println!("{}", bigint::small_power(3));
}
