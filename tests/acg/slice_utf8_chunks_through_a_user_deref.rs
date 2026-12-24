// `[u8]::utf8_chunks` of a type that derefs to `[u8]`, in a for loop (bstr's Display for BStr)
#[repr(transparent)]
pub struct BStr { bytes: [u8] }
impl BStr { fn new(b: &[u8]) -> &BStr { unsafe { &*(b as *const [u8] as *const BStr) } } }
impl std::ops::Deref for BStr { type Target = [u8]; fn deref(&self) -> &[u8] { &self.bytes } }
pub struct W(Vec<u8>);
impl std::ops::Deref for W { type Target = [u8]; fn deref(&self) -> &[u8] { &self.0 } }
fn main() {
    let b = BStr::new(b"ab\xffcd");
    for c in b.utf8_chunks() { print!("[{} {:?}]", c.valid(), c.invalid()); }
    let w = W(b"x\xfey".to_vec());
    for c in w.utf8_chunks() { print!("[{} {:?}]", c.valid(), c.invalid()); }
    println!(" {} {}", b.is_ascii(), w.is_ascii());
}
