// `impl ToOwned` for a program's own unsized type (winnow's BStr)
use std::borrow::{Borrow, ToOwned};
struct BStr([u8]);
impl BStr {
    fn new(b: &[u8]) -> &BStr { unsafe { &*(b as *const [u8] as *const BStr) } }
    fn as_bytes(&self) -> &[u8] { &self.0 }
}
impl ToOwned for BStr {
    type Owned = Vec<u8>;
    fn to_owned(&self) -> Self::Owned { Vec::from(self.as_bytes()) }
}
impl Borrow<BStr> for Vec<u8> {
    fn borrow(&self) -> &BStr { BStr::new(self) }
}
fn main() {
    let b = BStr::new(b"abc");
    let v: Vec<u8> = b.to_owned();
    println!("{:?}", v);
    let s = "x".to_owned();
    println!("{s}");
}
