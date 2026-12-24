// `offset_of!(T, f)` is a `usize`: as a method call's receiver, by any of its paths, and where only its type says what a
// collection holds.
use std::mem::{self, offset_of};

#[repr(C)]
#[allow(dead_code)]
struct D { a: u32, name: u32, c: u8 }

#[derive(Debug)]
#[allow(dead_code)]
struct U32<E>(u32, E);
impl<E> U32<E> {
    fn new(e: E, n: u32) -> Self { U32(n, e) }
}
#[derive(Debug)]
struct Little;

macro_rules! u32 {
    ($val:expr) => { U32::new(Little, $val) };
}

fn main() {
    // (ar_archive_writer's import descriptors)
    let table: [_; 2] = [u32!((offset_of!(D, name)).try_into().unwrap()), u32!(0)];
    println!("{table:?}");
    let small: u8 = mem::offset_of!(D, c).try_into().unwrap();
    let wide = u64::try_from(core::mem::offset_of!(D, c)).unwrap();
    println!("{small} {wide}");
    println!("{} {}", offset_of!(D, name).pow(2), offset_of!(D, c).to_string());
    // (unsigned: below 0 is None)
    println!("{:?} {}", offset_of!(D, name).checked_sub(7), offset_of!(D, a).wrapping_sub(1) == usize::MAX);
    let mut offsets = vec![];
    offsets.push(offset_of!(D, c));
    println!("{}", offsets[0].count_ones());
}
