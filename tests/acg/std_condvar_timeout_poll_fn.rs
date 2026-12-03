use std::future::{self, Future};
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};
fn main() {
    let m = Mutex::new(0u8);
    let cv = Condvar::new();
    // (a wait may end early, a spurious wakeup: waited again for what is left until the deadline)
    let deadline = Instant::now() + Duration::from_millis(20);
    let mut g = m.lock().unwrap();
    let timed_out = loop {
        let now = Instant::now();
        if now >= deadline {
            break true;
        }
        let (g2, r) = cv.wait_timeout(g, deadline - now).unwrap();
        g = g2;
        if r.timed_out() && Instant::now() >= deadline {
            break true;
        }
    };
    println!("{} {}", *g, timed_out);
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
