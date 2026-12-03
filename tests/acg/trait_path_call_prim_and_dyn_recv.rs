// A trait path call under `where Self: Tr<..>`, of a trait whose impls for one type differ in its arguments:
// a primitive receiver takes the impl of the call's arguments, and a `&dyn` receiver goes through its vtable
trait Pick<T> {
    fn pick(&self, x: T) -> u32;
}
trait Both {
    fn both(&self, x: bool) -> u32 where Self: Pick<bool> { Pick::pick(self, x) }
    fn other(&self, x: u8) -> u32 where Self: Pick<u8> { Pick::pick(self, x) }
}
impl Pick<u8> for u8 { fn pick(&self, x: u8) -> u32 { 100 + x as u32 } }
impl Pick<bool> for u8 { fn pick(&self, x: bool) -> u32 { 200 + x as u32 } }
impl Both for u8 {}
trait Tr<T> {
    fn get(&self, x: T) -> u32;
    fn dflt(&self) -> u32 { 7 }
}
struct A;
struct Bx;
impl Tr<u8> for A { fn get(&self, x: u8) -> u32 { 1 + x as u32 } }
impl Tr<bool> for A { fn get(&self, x: bool) -> u32 { 10 + x as u32 } }
impl Tr<u8> for Bx { fn get(&self, x: u8) -> u32 { 20 + x as u32 } fn dflt(&self) -> u32 { 8 } }
impl A {
    fn via(&self, o: &dyn Tr<u8>, x: u8) -> u32 where Self: Tr<u8> { Tr::get(o, x) + Tr::dflt(o) }
    fn own(&self, x: bool) -> u32 where Self: Tr<bool> { Tr::get(self, x) }
}
fn main() {
    println!("{} {}", 1u8.both(true), 1u8.other(5));
    println!("{}", A.via(&Bx, 3));
    println!("{}", A.via(&A, 3));
    println!("{}", A.own(true));
}
