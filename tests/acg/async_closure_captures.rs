// A non-`move` async closure's future changes the variables the closure captures; its arguments move into the future
use std::future::Future;

use std::task::{Context, Poll, Waker};
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop { if let Poll::Ready(v) = f.as_mut().poll(&mut cx) { return v; } }
}
fn main() {
    repeat_async_move();
    let mut n = 0;
    let mut v = Vec::new();
    {
        let mut f = async || { n += 1; };
        block_on(f());
        block_on(f());
    }
    {
        let mut g = async || { v.push(1); };
        block_on(g());
    }
    println!("{n} {v:?}");
    more();
}
fn more() {
    let mut total = 0;
    let mut log = Vec::new();
    {
        let mut add = async |x: i32, (a, b): (i32, i32)| { total += x + a + b; log.push(x); x * 2 };
        let r1 = block_on(add(1, (2, 3)));
        let r2 = block_on(add(10, (0, 0)));
        println!("{r1} {r2}");
    }
    let s = String::from("s");
    let show = async |t: String| format!("{s}{t}");
    println!("{} {}", block_on(show("a".into())), block_on(show("b".into())));
    let mut c = 5;
    let mut m = async move || { c += 1; c };
    println!("{} {total} {log:?}", block_on(m()));
}

fn repeat_async_move() {
    let mut prefix = String::from("prefix");
    let mut append = async move |part: &str| {
        prefix.push_str(part);
        prefix.len()
    };
    assert_eq!(block_on(append("a")), 7);
    assert_eq!(block_on(append("bc")), 9);
}
