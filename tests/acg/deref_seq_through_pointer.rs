// A slice's or str's method through a Box, Rc or Arc of a struct that derefs to it (aws-lc-rs 1.20's hkdf.rs,
// `r.split_at(1)` of an `r: &Arc<ZeroizeBoxSlice>` with `Deref<Target = [u8]>`): rustc's autoderef goes through the
// pointer, then the struct's Deref, to the slice's method
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

struct ZeroizeBoxSlice(Box<[u8]>);

impl Deref for ZeroizeBoxSlice {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for ZeroizeBoxSlice {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

struct Name(String);

impl Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

// (the struct's own method of the name, and the pointer's, still come first)
impl ZeroizeBoxSlice {
    fn first(&self) -> Option<&u8> {
        self.0.last()
    }
}

fn zeroize() -> ZeroizeBoxSlice {
    ZeroizeBoxSlice(vec![1u8, 2, 3].into_boxed_slice())
}

fn main() {
    let s: Arc<ZeroizeBoxSlice> = Arc::new(zeroize());
    let r = &s;
    let (a, b) = r.split_at(1);
    println!("{:?} {:?} {} {:?}", a, b, s.len(), s.iter().map(|x| x * 2).collect::<Vec<_>>());
    println!("{:?} {}", r.first(), Arc::strong_count(r));

    let rc = Rc::new(zeroize());
    println!("{:?} {:?} {}", rc.split_last(), rc.to_vec(), rc.contains(&2));

    let mut boxed = Box::new(zeroize());
    boxed.reverse();
    println!("{:?} {:?}", boxed.split_at(2), boxed.windows(2).count());

    let name = Arc::new(Name("hkdf-sha256".to_string()));
    println!("{} {:?} {}", name.len(), name.split_once('-'), name.to_uppercase());
    let boxed_name = Box::new(Name("label".to_string()));
    println!("{} {}", boxed_name.starts_with("lab"), boxed_name.chars().rev().collect::<String>());
}
