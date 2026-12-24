// A primitive's associated items through a `use` alias of it (unsafe-libyaml 0.2's `mod libc { pub use
// core::primitive::{i32 as c_int, ..} }`, `libc::c_int::MAX`, and `ptrdiff_t::from(..)` with `pub use
// core::primitive::i64 as ptrdiff_t`), and through std's primitive module written out, `core::primitive::i32::MAX`.
mod libc {
    pub use core::primitive::{i32 as c_int, i64 as c_long, u8 as c_uchar};
}
pub use core::primitive::i64 as ptrdiff_t;
use std::primitive::u16 as word;

fn main() {
    let a = libc::c_int::MAX;
    let b = ptrdiff_t::from(libc::c_int::MIN) - 1;
    let c: libc::c_uchar = 7;
    let d = libc::c_long::BITS;
    println!("{} {} {} {}", a, b, c, d);
    println!("{} {} {}", word::MAX, word::from(7u8) + 1, core::primitive::i32::MAX);
    println!("{} {}", std::primitive::u8::max(c, 9), core::primitive::f64::EPSILON > 0.0);
}
