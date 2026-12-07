// `?` on a capture held by value, and on a local's field: the value is moved out and read once, and dropped once
use std::cell::Cell;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

thread_local! { static DROPS: Cell<u32> = const { Cell::new(0) }; }

#[derive(Debug)]
struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        DROPS.with(|d| d.set(d.get() + 1));
    }
}
fn drops() -> u32 {
    DROPS.with(|d| d.get())
}

fn make(n: u32) -> Result<D, String> {
    if n > 0 { Ok(D(n)) } else { Err(format!("no {n}")) }
}

fn by_move_closure(n: u32) -> Result<u32, String> {
    let child = make(n);
    let f = move || -> Result<u32, String> {
        let d = child?;
        Ok(d.0 + 1)
    };
    f()
}

fn by_closure(n: u32) -> Option<String> {
    let child: Option<String> = if n > 0 { Some(n.to_string()) } else { None };
    let f = || Some(child? + "!");
    f()
}

fn status(n: u32) -> impl Future<Output = Result<u32, String>> {
    let child = make(n);
    async {
        let mut child = child?;
        child.0 *= 10;
        Ok(child.0)
    }
}

fn output(n: u32) -> impl Future<Output = Result<u32, String>> {
    let child = make(n);
    async { Ok(child?.0 + 100) }
}

fn field(n: u32) -> Option<u32> {
    let mut pair = (n, if n > 0 { Some(D(n)) } else { None });
    let d = pair.1?;
    pair.1 = Some(D(d.0 * 2));
    Some(d.0 + pair.0 + pair.1.as_ref().map_or(0, |x| x.0))
}

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn main() {
    println!("{:?} {:?} drops {}", by_move_closure(3), by_move_closure(0), drops());
    println!("{:?} {:?}", by_closure(4), by_closure(0));
    println!("{:?} {:?} drops {}", block_on(status(5)), block_on(status(0)), drops());
    println!("{:?} {:?} drops {}", block_on(output(6)), block_on(output(0)), drops());
    println!("{:?} {:?} drops {}", field(7), field(0), drops());
}
