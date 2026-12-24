use std::pin::Pin;
struct Noisy(u32);
impl Drop for Noisy { fn drop(&mut self) { println!("drop {}", self.0); } }
trait Run { fn run(self: Pin<Box<Self>>) -> u32; }
struct L { n: Noisy }
impl Run for L { fn run(self: Pin<Box<Self>>) -> u32 { self.n.0 } }
fn main() { let l: Pin<Box<dyn Run>> = Box::pin(L { n: Noisy(7) }); let v = l.run(); println!("ret {}", v); println!("end"); }
