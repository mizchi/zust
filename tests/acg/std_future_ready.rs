use std::future::{self, Future, Ready};
use core::future::Pending;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
type RF<T> = Ready<std::io::Result<T>>;
fn mk() -> RF<u8> { future::ready(Ok(3)) }
async fn awaited_ready() -> u8 {
    let future = std::future::ready(3u8);
    let value: u8 = future.await;
    value + std::future::ready(5u8).await
}
fn main() {
    let mut f = mk();
    let mut cx = Context::from_waker(Waker::noop());
    match Pin::new(&mut f).poll(&mut cx) { Poll::Ready(v) => println!("{:?}", v.unwrap()), Poll::Pending => println!("pending") }
    let mut p: Pending<u8> = std::future::pending::<u8>();
    println!("{}", Pin::new(&mut p).poll(&mut cx).is_pending());
    println!("{}", std::future::ready(5u8).into_inner());
    {
        let r = Ready { value: 7u8 };
        struct Ready { value: u8 }
        assert_eq!(r.value, 7);
    }
    {
        fn Ready() -> u8 { 9 }
        assert_eq!(Ready(), 9);
    }
    {
        macro_rules! Ready { () => { 1 } }
        let (Ready @ _,) = (3,);
        assert_eq!(Ready!() + Ready, 4);
    }
    {
        let (Ready,) = (3,);
        assert_eq!(Ready, 3);
    }
}
