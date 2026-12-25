#![allow(dead_code)]

// The caller is outside both modules, even on their closing line.
trait Override { fn round(self) -> u32; }
impl Override for &f64 { fn round(self) -> u32 { 9 } }
mod a { pub trait Extra { fn f(&self); } } mod b { pub trait Extra { fn f(&self); } } fn main() { let x = &1.8f64; println!("{}", x.round()); }
