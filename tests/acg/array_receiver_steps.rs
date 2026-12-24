#![allow(dead_code)]
trait Marker {}
impl Marker for i16 {}
trait Kind { type Item; }
impl Kind for u8 { type Item = u16; }
impl Kind for i8 { type Item = i16; }
trait Tail { fn last(&self) -> u32; }
impl<T: Kind> Tail for [T; 2] where T::Item: Marker { fn last(&self) -> u32 { 9 } }
trait Rv { fn reverse(self) -> u32; }
impl Rv for &[u8] { fn reverse(self) -> u32 { self[0] as u32 + self.len() as u32 } }

fn main() {
    let mut a = [1u8, 2];
    let n: u32 = a.reverse();
    println!("{n} {:?}", a.last());
    a[0] = 3;
    println!("{a:?} {}", [1i8, 2].last());
    let mut b = [1i8, 2];
    b.reverse();
    println!("{b:?}");
}
