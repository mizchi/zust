// A primitive's function named by its alias through the alias's modules, `libc::c_int::try_from(x)` (mio).
mod ffi {
    pub type c_int = i32;
    pub type c_uint = u32;
    pub mod inner {
        pub type Wide = u64;
    }
}
use std::convert::TryFrom;
type Local = i16;
fn main() {
    let big: u128 = 70_000;
    println!("{:?}", ffi::c_int::try_from(big).unwrap_or(ffi::c_int::MAX));
    println!("{:?}", ffi::c_uint::try_from(-1i64).is_err());
    println!("{:?}", ffi::c_uint::from(7u8));
    println!("{:?}", ffi::inner::Wide::from(9u32) + ffi::inner::Wide::try_from(3i8).unwrap());
    println!("{:?}", Local::try_from(big).is_err());
    println!("{:?}", ffi::c_int::from_str_radix("ff", 16));
    println!("{:?}", ffi::c_int::default());
    println!("{:?}", <ffi::c_int>::try_from(5u64));
}
