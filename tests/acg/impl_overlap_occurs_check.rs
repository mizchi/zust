// Impls that would overlap only for an infinite type (T = Wrapping<T>): no conflict (zerocopy's SizeEq)
use std::mem::MaybeUninit;
use std::num::Wrapping;
trait SizeEq<Src: ?Sized> { fn n() -> u32; }
impl<T> SizeEq<T> for MaybeUninit<T> { fn n() -> u32 { 2 } }
impl<T> SizeEq<Wrapping<T>> for MaybeUninit<T> { fn n() -> u32 { 5 } }
fn main() {
    println!("{} {}", <MaybeUninit<u8> as SizeEq<u8>>::n(), <MaybeUninit<u8> as SizeEq<Wrapping<u8>>>::n());
}
