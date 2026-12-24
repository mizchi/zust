use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct Trace(&'static str);

impl Drop for Trace {
    fn drop(&mut self) {
        println!("{} {}", self.0, std::thread::panicking());
        if self.0 == "panic" { panic!("drop during cancellation"); }
    }
}

impl Future for Trace {
    type Output = ();
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        Poll::Pending
    }
}

async fn inner() {
    let _x = Trace("inner");
    Trace("pending").await;
    panic!("resumed after cancellation");
}

fn main() {
    let mut task = Box::pin(async {
        let _x = Trace("outer");
        inner().await;
    });
    let mut cx = Context::from_waker(Waker::noop());
    assert!(task.as_mut().poll(&mut cx).is_pending());
    assert!(task.as_mut().poll(&mut cx).is_pending());
    println!("cancel");
    drop(task);

    std::panic::set_hook(Box::new(|_| {}));
    let mut task = Box::pin(async {
        let _x = Trace("cleanup");
        Trace("panic").await;
    });
    assert!(task.as_mut().poll(&mut cx).is_pending());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(task)));
    assert!(result.is_err());

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut task = Box::pin(async {
            let _x = Trace("poll");
            panic!("poll failed");
        });
        let _ = task.as_mut().poll(&mut cx);
    }));
    assert!(result.is_err());
}
