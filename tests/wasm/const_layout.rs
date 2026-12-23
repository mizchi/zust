use std::alloc::Layout;
use std::mem::{align_of, size_of};
use std::sync::atomic::AtomicUsize;
#[repr(C)]
struct Pair {
    x: usize,
    y: *const u8,
}
const _: () = assert!(align_of::<AtomicUsize>() % align_of::<usize>() == 0);
const _: () = assert!(align_of::<usize>() == 4);
const _: () = assert!(size_of::<isize>() == 4);
const _: () = assert!(size_of::<*mut u8>() == 4);
const _: () = assert!(size_of::<&[u8]>() == 8);
const _: () = assert!(align_of::<&str>() == 4);
const _: () = assert!(size_of::<Option<&u8>>() == 4);
const _: () = assert!(size_of::<[usize; 4]>() == 16);
const _: () = assert!(size_of::<Pair>() == 8);
const L: Layout = Layout::new::<Pair>();
const P: usize = size_of::<*const u8>();
const W: usize = align_of::<usize>();
fn main() {
    let a = 17u8;
    for item in [Some(&a), None] {
        println!("{}", item.copied().unwrap_or(0));
    }
    println!("{} {} {} {}", L.size(), L.align(), P, W);
}
