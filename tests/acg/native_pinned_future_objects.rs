use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct Once(u32);

impl Future for Once {
    type Output = u32;

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u32> {
        Poll::Ready(self.0)
    }
}

fn poll<F: Future + ?Sized>(future: Pin<&mut F>, cx: &mut Context<'_>) -> Poll<F::Output> {
    F::poll(future, cx)
}

fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    let mut local: Pin<Box<dyn Future<Output = u32>>> = Box::pin(Once(31));
    let boxed: Box<dyn Future<Output = u32> + Send> = Box::new(Once(32));
    let raw = Box::into_raw(boxed);
    let mut restored = Pin::from(unsafe { Box::from_raw(raw) });
    let manual: Box<dyn Future<Output = u32>> = Box::new(Once(33));
    let raw = Box::into_raw(manual);
    let direct = unsafe { Pin::new_unchecked(&mut *raw).poll(&mut cx) };
    drop(unsafe { Box::from_raw(raw) });
    println!("{:?} {:?} {direct:?}", poll(local.as_mut(), &mut cx), poll(restored.as_mut(), &mut cx));
    let mut replaced = std::mem::replace(&mut local, Box::pin(std::future::pending()));
    println!("{} {:?} {:?}", std::mem::size_of::<std::future::Pending<u32>>(),
        poll(replaced.as_mut(), &mut cx), poll(local.as_mut(), &mut cx));
}
