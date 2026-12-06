// async fn / async blocks / async closures are futures whose body runs at the first poll (docs/language.md)
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

fn noop_raw() -> RawWaker {
    fn clone(_: *const ()) -> RawWaker { noop_raw() }
    fn noop(_: *const ()) {}
    static VT: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    RawWaker::new(std::ptr::null(), &VT)
}

fn block_on<F: Future>(f: F) -> F::Output {
    let waker = unsafe { Waker::from_raw(noop_raw()) };
    let mut cx = Context::from_waker(&waker);
    let mut f = Box::pin(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

async fn add(a: u32, b: u32) -> u32 {
    println!("add {a} {b}");
    a + b
}

async fn parse(s: &str) -> Result<u32, std::num::ParseIntError> {
    let n: u32 = s.parse()?;
    Ok(add(n, 1).await)
}

struct Counter {
    n: u32,
}

impl Counter {
    async fn bump(&mut self) -> u32 {
        self.n += 1;
        self.n
    }
    async fn get(&self) -> u32 {
        self.n
    }
}

// (a hand-written future, given where `impl Future<Output = u32>` is the result)
struct Two;
impl Future for Two {
    type Output = u32;
    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<u32> {
        Poll::Ready(2)
    }
}

fn two() -> impl Future<Output = u32> {
    Two
}

fn boxed(k: u32) -> Pin<Box<dyn Future<Output = u32>>> {
    Box::pin(async move { k * 10 })
}

async fn twice<F: Future<Output = u32>>(f: F) -> u32 {
    let v = f.await;
    v * 2
}

fn main() {
    // (not polled: the body does not run)
    let unpolled = add(100, 200);
    drop(unpolled);
    let f = add(1, 2);
    println!("made");
    println!("{}", block_on(f));
    println!("{:?}", block_on(parse("41")));
    println!("{}", block_on(parse("x")).is_err());
    let mut c = Counter { n: 0 };
    block_on(c.bump());
    block_on(c.bump());
    println!("{}", block_on(c.get()));
    println!("{}", block_on(two()));
    println!("{}", block_on(boxed(4)));
    println!("{}", block_on(twice(async { 21 })));
    let v = [5u32, 6, 7];
    println!("{}", block_on(async { v[async { 1 }.await] }));
    let base = 3;
    let mul = async move |x: u32| x * base;
    println!("{}", block_on(mul(5)));
    let futs: Vec<Pin<Box<dyn Future<Output = u32>>>> = vec![boxed(1), Box::pin(add(2, 3))];
    for f in futs {
        println!("{}", block_on(f));
    }
}
