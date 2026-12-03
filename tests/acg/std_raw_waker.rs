use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

thread_local! { static LOG: Cell<u32> = Cell::new(0); }

fn bump(n: u32) {
    LOG.with(|l| l.set(l.get() * 10 + n));
}

static VTABLE: RawWakerVTable = RawWakerVTable::new(clone_w, wake_w, wake_by_ref_w, drop_w);

unsafe fn clone_w(p: *const ()) -> RawWaker {
    bump(1);
    RawWaker::new(p, &VTABLE)
}
unsafe fn wake_w(_p: *const ()) {
    bump(2);
}
unsafe fn wake_by_ref_w(_p: *const ()) {
    bump(3);
}
unsafe fn drop_w(_p: *const ()) {
    bump(4);
}

struct Twice(u8);
impl Future for Twice {
    type Output = u8;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u8> {
        if self.0 == 0 {
            self.0 = 1;
            cx.waker().wake_by_ref();
            Poll::Pending
        } else {
            Poll::Ready(7)
        }
    }
}

fn main() {
    let data = 5usize;
    let w = unsafe { Waker::from_raw(RawWaker::new(&data as *const usize as *const (), &VTABLE)) };
    let w2 = w.clone();
    println!("same: {}", w.will_wake(&w2));
    w2.wake();
    let mut cx = Context::from_waker(&w);
    let mut f = Twice(0);
    let a = Pin::new(&mut f).poll(&mut cx).is_pending();
    let b = Pin::new(&mut f).poll(&mut cx);
    println!("{a} {:?}", matches!(b, Poll::Ready(7)));
    drop(w);
    println!("log: {}", LOG.with(|l| l.get()));
    let n = Waker::noop();
    n.wake_by_ref();
    println!("noop ok");
}
