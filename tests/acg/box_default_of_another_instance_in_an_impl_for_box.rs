// `Box::default()` in bstr's `impl Default for Box<BStr>` where a `Box<[u8]>` is expected: std's Default for that
// instance, not the impl around it
#[repr(transparent)]
pub struct BStr { bytes: [u8] }
impl BStr {
    fn from_boxed_bytes(slice: Box<[u8]>) -> Box<BStr> { unsafe { Box::from_raw(Box::into_raw(slice) as _) } }
    fn len(&self) -> usize { self.bytes.len() }
}
impl Default for Box<BStr> {
    fn default() -> Self { BStr::from_boxed_bytes(Box::default()) }
}
fn main() {
    let b: Box<BStr> = Default::default();
    let c: Box<[u32]> = Box::default();
    let d: Box<u8> = Box::default();
    println!("{} {} {}", b.len(), c.len(), d);
}
