// `[].as_bstr()` of a trait implemented for `[u8]` and `[u8; N]` alone (bstr's ByteSlice): an empty array of `u8`, as
// rustc's probe of `[_; 0]` finds the one impl
#[repr(transparent)]
pub struct BStr { bytes: [u8] }
impl BStr {
    fn new(b: &[u8]) -> &BStr { unsafe { &*(b as *const [u8] as *const BStr) } }
}
pub trait ByteSlice {
    fn as_bytes(&self) -> &[u8];
    fn as_bstr(&self) -> &BStr { BStr::new(self.as_bytes()) }
}
impl ByteSlice for [u8] { fn as_bytes(&self) -> &[u8] { self } }
impl<const N: usize> ByteSlice for [u8; N] { fn as_bytes(&self) -> &[u8] { self } }
struct Chunk<'a> { valid: &'a str, invalid: &'a BStr }
fn empty<'a>() -> Chunk<'a> { Chunk { valid: "", invalid: [].as_bstr() } }
fn main() {
    let c = empty();
    let d: &BStr = [].as_bstr();
    println!("{} {} {} {}", c.valid.len(), c.invalid.bytes.len(), d.bytes.len(), [1, 2].as_bytes().len());
}
