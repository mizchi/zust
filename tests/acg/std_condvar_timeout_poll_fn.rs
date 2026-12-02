use std::future::{self, Future};
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;
fn main() {
    let m = Mutex::new(0u8);
    let cv = Condvar::new();
    let g = m.lock().unwrap();
    let (g, r) = cv.wait_timeout(g, Duration::from_millis(20)).unwrap();
    println!("{} {}", *g, r.timed_out());
    drop(g);
    let a = Arc::new(5u32);
    let p = Arc::into_raw(a);
    unsafe { Arc::increment_strong_count(p) };
    let a = unsafe { Arc::from_raw(p) };
    println!("{}", Arc::strong_count(&a));
    unsafe { Arc::decrement_strong_count(p) };
    println!("{}", Arc::strong_count(&a));
    let mut n = 0;
    let mut f = future::poll_fn(|_cx: &mut Context<'_>| { n += 1; if n < 2 { Poll::Pending } else { Poll::Ready(n) } });
    let mut cx = Context::from_waker(Waker::noop());
    println!("{}", Pin::new(&mut f).poll(&mut cx).is_pending());
    println!("{:?}", matches!(Pin::new(&mut f).poll(&mut cx), Poll::Ready(2)));
}
