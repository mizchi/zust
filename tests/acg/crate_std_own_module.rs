// `crate::std::..` where `std` is a module of the program's own: its items, not the standard library's.
mod std { pub const K: u8 = 4; pub fn f() -> u8 { 7 } pub mod fmt { pub fn g() -> u8 { 9 } pub struct Q; impl Q { pub fn h() -> u8 { 2 } } } }
mod e { pub fn t() -> u8 { crate::std::f() + crate::std::K + crate::std::fmt::g() + crate::std::fmt::Q::h() } }
fn main() { println!("{}", e::t()); }
