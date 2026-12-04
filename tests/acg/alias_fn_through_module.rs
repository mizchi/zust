// A primitive's function named by its alias through the module that has the alias, `libc::c_int::try_from(x)` (mio).
// A module without the alias is an error (tests/compile_errors/alias_fn_missing_module.rs).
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
    // (core::ffi's C types by std's own paths)
    println!("{:?} {} {:?}", std::ffi::c_int::try_from(1u8), core::ffi::c_uint::from(2u8), std::os::raw::c_long::try_from(3u8));
}
