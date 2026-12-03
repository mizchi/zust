// `crate::std::..` with the root's `extern crate std;`, beside modules of the crate named as std's (uuid).
extern crate std;
pub struct U(pub u32);
mod e {
    use crate::std::fmt;
    pub struct E(pub u8);
    impl fmt::Display for E {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(&self.0, f) }
    }
}
mod m {
    use core::{mem::MaybeUninit, ptr, slice, str::FromStr};
    use crate::{
        std::{borrow::Borrow, fmt, str},
        U,
    };
    impl fmt::LowerHex for U {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{:x}", self.0) }
    }
    impl fmt::Display for U {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::LowerHex::fmt(self, f) }
    }
    impl std::fmt::Debug for U {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::LowerHex::fmt(self, f) }
    }
    pub fn parse(s: &str) -> u32 { let b: &str = s.borrow(); str::from_utf8(b.as_bytes()).unwrap().len() as u32 + u32::from_str("7").unwrap() }
    pub fn z() -> usize { let m = MaybeUninit::<u8>::uninit(); let p: *const u8 = ptr::null(); let _ = m; let e: &[u8] = unsafe { slice::from_raw_parts(ptr::NonNull::<u8>::dangling().as_ptr(), 0) }; e.len() + p.is_null() as usize }
}
pub mod cmp { pub fn z() -> usize { 1 } }
pub mod clone { pub fn z() -> usize { 1 } }
mod h {
    pub fn s() -> usize { crate::std::mem::size_of::<u32>() + crate::std::cmp::max(1usize, 2) }
    pub fn t(x: &u8) -> u8 { crate::std::clone::Clone::clone(x) }
}
fn main() {
    println!("{} {} {} {}", cmp::z(), h::s(), h::t(&3), clone::z());
    let u = U(0xabc);
    println!("{} {:?} {:x} {} {} {}", u, u, u, e::E(5), m::parse("abc"), m::z());
}
