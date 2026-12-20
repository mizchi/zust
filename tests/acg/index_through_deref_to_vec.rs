// Indexing a struct whose `Deref` / `DerefMut` target is a `Vec` (or an array), through `&self` and by value:
// `self[..] == other[..]` of bstr 1.14's `PartialEq for BString` (`Deref<Target = Vec<u8>>`), as rustc's autoderef
// finds the Vec's `Index`
use std::ops::{Deref, DerefMut};

struct BString {
    bytes: Vec<u8>,
}

impl Deref for BString {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        &self.bytes
    }
}

impl DerefMut for BString {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.bytes
    }
}

impl PartialEq for BString {
    fn eq(&self, other: &BString) -> bool {
        self[..] == other[..]
    }
}

struct Grid {
    cells: [u32; 4],
}

impl Deref for Grid {
    type Target = [u32; 4];
    fn deref(&self) -> &[u32; 4] {
        &self.cells
    }
}

fn tail(b: &BString) -> &[u8] {
    &b[1..]
}

fn main() {
    let mut a = BString { bytes: vec![1, 2, 3] };
    let b = BString { bytes: vec![1, 2, 3] };
    println!("{} {} {:?}", a == b, a[1], tail(&a));
    a[0] = 9;
    println!("{} {:?}", a == b, &a[..2]);
    let g = Grid { cells: [4, 5, 6, 7] };
    println!("{} {:?}", g[2], &g[1..3]);
}
