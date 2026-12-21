fn alignment<T>() -> &'static usize {
    &core::mem::align_of::<T>()
}
fn s() -> &'static usize {
    &std::mem::size_of::<u64>()
}
use std::fmt::Debug;
fn a() -> &'static &'static dyn Debug {
    &(&9i64 as &dyn Debug)
}
#[inline(never)]
fn clobber() -> u64 {
    let a = [0x1111_1111_1111_1111u64; 32];
    a.iter().fold(0, |s, x| s ^ x.rotate_left(3))
}
fn main() {
    let r = a();
    let n = s();
    println!("{} {}", alignment::<u8>(), alignment::<u32>());
    let z = clobber();
    println!("{:?} {} {}", r, z, n);
}
