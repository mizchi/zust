use std::mem::MaybeUninit;
trait AsyncWrite { fn poll_w(&mut self) -> u8; }
struct Write<'a, W: ?Sized> { w: &'a mut W, buf: &'a [u8] }
trait AsyncWriteExt: AsyncWrite {
    fn write<'a>(&'a mut self, src: &'a [u8]) -> Write<'a, Self> where Self: Unpin { Write { w: self, buf: src } }
}
impl<W: AsyncWrite + ?Sized> AsyncWriteExt for W {}
struct Cell<T> { v: std::cell::UnsafeCell<MaybeUninit<T>> }
impl<T> Cell<T> {
    fn with_mut<R>(&self, f: impl FnOnce(*mut MaybeUninit<T>) -> R) -> R { f(self.v.get()) }
    fn set(&self, value: T) { unsafe { self.with_mut(|ptr| (*ptr).as_mut_ptr().write(value)); } }
    fn get(&self) -> &T { unsafe { (*self.v.get()).assume_init_ref() } }
}
fn main() { let c = Cell { v: std::cell::UnsafeCell::new(MaybeUninit::uninit()) }; c.set(5u32); println!("{}", c.get()); }
