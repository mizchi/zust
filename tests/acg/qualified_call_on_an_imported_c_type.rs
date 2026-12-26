// A qualified call on one of core::ffi's C types by its imported name, `<c_int>::max_value()` (wait-timeout's
// `cmp::min(<c_int>::max_value() as u64, timeout)` after `use libc::{self, c_int}`): the primitive's associated fn
use core::ffi::{c_int, c_uint};
use std::os::raw::c_long;

fn clamp(timeout: u64) -> c_int {
    std::cmp::min(<c_int>::max_value() as u64, timeout) as c_int
}

fn main() {
    println!("{} {}", clamp(5), clamp(u64::MAX));
    println!("{} {}", <c_int>::min_value(), <c_uint>::max_value());
    println!("{}", <c_long>::max_value());
    println!("{:?}", <c_int>::try_from(300u64));
}
