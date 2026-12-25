#![allow(dead_code)]

mod first { pub trait Duplicate { fn other(&self); } }
mod second { pub trait Duplicate { fn other(&self); } }

trait Float {}
impl Float for f64 {}
trait Real { fn round(self) -> Self; }
impl<T: Float> Real for T {
    fn round(self) -> Self { self }
}

trait Override { fn floor(self) -> u32; }
impl Override for &f64 {
    fn floor(self) -> u32 { 9 }
}

fn main() {
    let values = ["a", "b", "c"];
    let label = |v: &f64| values[v.round() as usize];
    let number = &1.8f64;
    println!("{} {}", label(number), number.floor());
}
