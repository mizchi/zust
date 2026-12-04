// An integer alias's constant through its modules, `libc::c_uint::MAX` (socket2).
mod libc {
    pub type c_uint = u32;
    pub type c_int = i32;
    pub mod inner {
        pub type c_short = i16;
    }
}
type Local = u8;
use libc::c_uint;

fn main() {
    let t = std::cmp::min(5u128, libc::c_uint::MAX as u128) as libc::c_uint;
    println!("{} {} {} {}", t, libc::c_int::MIN, Local::MAX, libc::c_uint::BITS);
    println!("{} {}", c_uint::MAX, libc::inner::c_short::MIN);
    println!("{} {}", crate::libc::c_int::MAX, self::libc::inner::c_short::MAX);
    println!("{} {}", std::ffi::c_uint::MAX, core::ffi::c_int::MIN);
    println!("{}", std::os::raw::c_ushort::MAX);
}
