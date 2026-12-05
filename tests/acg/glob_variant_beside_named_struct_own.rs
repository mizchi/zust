// The same with a program's own enum: `use e::Ord2::*;` beside `struct Acquire { n }`
mod e { #[derive(Clone, Copy)] pub enum Ord2 { Acquire, Release } }
use e::Ord2::*;
pub struct Acquire { pub n: usize }
fn f(o: e::Ord2) -> u8 { match o { e::Ord2::Acquire => 1, e::Ord2::Release => 2 } }
fn main() { let a = Acquire { n: 4 }; println!("{} {} {}", f(Acquire), f(Release), a.n); }
