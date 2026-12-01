// `Box::default()` where the Box's type is known, a field's or a let's, of a type with its own Default
// (miniz_oxide's `huff: Box::default()` and `let mut b: Box<InflateState> = Box::default();`)
#[derive(Default, Debug)]
struct Huff { codes: [u16; 4], n: u8 }
struct S { huff: Box<Huff>, k: u32 }
struct St { v: Vec<u8>, f: bool }
impl Default for St {
    fn default() -> St { St { v: vec![1, 2], f: true } }
}
fn main() {
    let s = S { huff: Box::default(), k: 3 };
    let mut b: Box<St> = Box::default();
    b.v.push(3);
    let z: Box<u32> = Box::default();
    println!("{:?} {} {:?} {} {}", s.huff, s.k, b.v, b.f, z);
}
