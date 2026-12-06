// An `async fn`'s parameters (`_`, named, patterns) drop with its future in rustc's order
use std::future::Future;
use std::task::{Context, Poll, Waker};
struct Guard(&'static str);
impl Drop for Guard { fn drop(&mut self) { println!("drop {}", self.0); } }
async fn hold(_: Guard, _: Guard) { println!("body"); }
async fn hold1(_: Guard) {}
async fn hold2((_, b): (Guard, Guard)) { println!("body2 {}", b.0); }
fn main() {
    let f = hold(Guard("a"), Guard("b"));
    println!("made");
    let mut f = Box::pin(f);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(f.as_mut().poll(&mut cx), Poll::Ready(())));
    println!("polled");
    drop(hold1(Guard("c")));
    let g = hold2((Guard("e"), Guard("f")));
    println!("made2");
    let mut g = Box::pin(g);
    let _ = g.as_mut().poll(&mut cx);
    println!("end");
}
