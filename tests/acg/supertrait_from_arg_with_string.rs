// A supertrait written with an argument (`trait UInt: From<u8>`) in a program that also converts into a String
// (which brings the prelude's From impls): `impl UInt for u16` holds through u16's builtin From<u8>
trait UInt: Copy + From<u8> {}
impl UInt for u16 {}
fn w<U: UInt>(x: u8) -> U { U::from(x) }
fn main() {
    let s = String::from("a");
    let v: u16 = w(7);
    println!("{} {}", s, v);
}
