// A range index of a type of the program's with its own `Index<Range<usize>>` impl is that impl's Output, not the
// slice its Deref gives: bstr's `for &b in self[s..e].as_bytes()` in BStr's Debug impl
use std::fmt;
use std::ops;

#[repr(transparent)]
pub struct BStr {
    bytes: [u8],
}

impl BStr {
    fn new(slice: &[u8]) -> &BStr {
        unsafe { &*(slice as *const [u8] as *const BStr) }
    }
    fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl ops::Deref for BStr {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl ops::Index<ops::Range<usize>> for BStr {
    type Output = BStr;
    fn index(&self, r: ops::Range<usize>) -> &BStr {
        BStr::new(&self.bytes[r.start..r.end])
    }
}

impl fmt::Debug for BStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (s, e) = (0, self.bytes.len());
        for &b in self[s..e].as_bytes() {
            write!(f, "{:02x}", b)?;
        }
        Ok(())
    }
}

fn sum(x: &BStr) -> usize {
    let (s, e) = (1, x.bytes.len());
    let mut n = 0;
    for &b in x[s..e].as_bytes() {
        n += b as usize;
    }
    n
}

fn main() {
    let x = BStr::new(b"ab\xffc");
    println!("{:?} {}", x, sum(x));
    let y = &x[1..3];
    let it = y.as_bytes();
    println!("{} {:?}", it.len(), it);
    let z = x[0..2].as_bytes();
    println!("{:?} {}", z, x[2..4].len());
}
