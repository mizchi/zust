// pin-project-lite's expansion: one anonymous const holds the projection struct, the inherent `project` on the
// outer type, and an empty `trait MustNotImplDrop {}` with its impls. The empty trait brings no method into scope,
// so the block is hoisted as one without it and `project()` is found outside (tokio's `Sleep`, `ReadToEnd`)
use std::future::Future;
use std::marker::PhantomPinned;
use std::pin::Pin;
use std::task::{Context, Poll};
pub struct Rd<'a, R: ?Sized> { reader: &'a mut R, read: usize, _pin: PhantomPinned }
#[allow(explicit_outlives_requirements, single_use_lifetimes)] const _: () = { #[allow(dead_code)] pub(crate) struct Projection<'__pin, 'a, R: ?Sized> where Rd<'a, R>: '__pin { reader: &'__pin mut (&'a mut R), read: &'__pin mut (usize), _pin: Pin<&'__pin mut (PhantomPinned)> } impl<'a, R: ?Sized> Rd<'a, R> { #[inline] pub(crate) fn project<'__pin>(self: Pin<&'__pin mut Self>) -> Projection<'__pin, 'a, R> { unsafe { let Self { reader, read, _pin } = self.get_unchecked_mut(); Projection { reader: ({ reader }), read: ({ read }), _pin: ({ Pin::new_unchecked(_pin) }) } } } } trait MustNotImplDrop {} #[allow(clippy::drop_bounds, drop_bounds)] impl<T: ?Sized + Drop> MustNotImplDrop for T {} impl<'a, R: ?Sized> MustNotImplDrop for Rd<'a, R> {} };
pub trait Src { fn get(&mut self) -> usize; }
pub struct Child(pub usize);
impl Src for Child { fn get(&mut self) -> usize { self.0 } }
impl<R: Src + ?Sized> Future for Rd<'_, R> {
    type Output = usize;
    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<usize> {
        let me = self.project();
        *me.read += me.reader.get();
        Poll::Ready(*me.read)
    }
}
fn main() {
    let mut c = Child(4);
    let mut r = Rd { reader: &mut c, read: 1, _pin: PhantomPinned };
    let mut cx = Context::from_waker(std::task::Waker::noop());
    let mut p = unsafe { Pin::new_unchecked(&mut r) };
    let a = p.as_mut().poll(&mut cx);
    let b = p.as_mut().poll(&mut cx);
    println!("{:?} {:?}", a, b);
}
