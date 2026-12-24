// A program's Deref whose target is a Box, `Zeroizing<Box<[u8]>>`'s, or an array, `Zeroizing<[u8; 32]>`'s (zeroize's
// `impl<Z> Deref for Zeroizing<Z> { type Target = Z; }`): a `&W<Box<..>>` coerces through the Box's own deref too, to
// its contents (`&[u8]`, `&str`, `&u32`), a `&mut` through DerefMut (rsa's `be_pad_into`), and a method of the slice
// (`len`, `iter`, `copy_from_slice`) is found through both
use std::ops::{Deref, DerefMut};

pub struct W<Z: ?Sized>(Z);
impl<Z: ?Sized> Deref for W<Z> {
    type Target = Z;
    fn deref(&self) -> &Z {
        &self.0
    }
}
impl<Z: ?Sized> DerefMut for W<Z> {
    fn deref_mut(&mut self) -> &mut Z {
        &mut self.0
    }
}

// (and a Deref to a Box of its own, not generic)
pub struct B(Box<[u8]>);
impl Deref for B {
    type Target = Box<[u8]>;
    fn deref(&self) -> &Box<[u8]> {
        &self.0
    }
}

fn pad_into(a: &[u8], out: &mut [u8]) {
    out[..a.len()].copy_from_slice(a);
}
fn length(a: &str) -> usize {
    a.len()
}
fn next(a: &u32) -> u32 {
    *a + 1
}
fn sum(a: &[u8]) -> u8 {
    a.iter().sum()
}
fn set_first(a: &mut [u8]) {
    a[0] = 9;
}

fn main() {
    let bytes = W(vec![1u8, 2].into_boxed_slice());
    let mut out = W(vec![0u8; 3]);
    pad_into(&bytes, &mut out);
    println!("{:?}", &out[..]);

    let text = W(Box::new(String::from("abc")));
    let number = W(Box::new(41u32));
    let vec = W(Box::new(vec![1u8, 2, 3]));
    let mut slice = W(vec![1u8, 2].into_boxed_slice());
    let nested = W(Box::new(W(vec![5u8, 6])));
    set_first(&mut slice);
    println!("{} {} {} {:?} {}", length(&text), next(&number), sum(&vec), &slice[..], sum(&nested));

    let mut array = W([1u8, 2, 3]);
    let n = array.len();
    let total: u8 = array.iter().sum();
    array.copy_from_slice(&[4, 5, 6]);
    let first = array.first().copied();
    array.reverse();
    let view: &[u8] = array.as_ref();
    let mut boxed = W(vec![7u8, 8].into_boxed_slice());
    let m = boxed.len();
    boxed.fill(1);
    let last = boxed.last().copied();
    let own = B(vec![9u8, 10, 11].into_boxed_slice());
    let k = own.len();
    let j = own.iter().map(|x| *x as u32).sum::<u32>();
    let boxed_str = W(String::from("hi").into_boxed_str());
    println!("{n} {total} {first:?} {view:?} {m} {last:?} {:?} {k} {j} {} {}", &boxed[..], boxed_str.len(), boxed_str.to_uppercase());
}
