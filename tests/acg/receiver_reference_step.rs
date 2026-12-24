#![allow(dead_code, unused_mut)]
#[derive(Debug, Clone)]
struct Value(u32);
impl Value {
    fn clone(self) -> u32 { 50 }
    fn by_ref(self) -> u8 { 51 }
    fn inspect(&mut self) -> u32 { 52 }
}
trait Shared { fn by_ref(&self) -> u32; }
impl<T> Shared for &T { fn by_ref(&self) -> u32 { 1 } }
trait Inspect { fn inspect(self) -> u32; }
impl Inspect for &Value { fn inspect(self) -> u32 { self.0 } }

fn main() {
    let mut v = Value(7);
    let c: Value = (&v).clone();
    let n: u32 = (&v).by_ref();
    println!("{c:?} {n} {}", v.inspect());
    println!("{} {} {}", Value(2).clone(), Value(3).by_ref(), (&mut v).inspect());
}
