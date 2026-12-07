mod support {
    pub use std::future::poll_fn;
    pub use std::task::Poll;
}
fn main() {
    let f = support::poll_fn(|_cx| support::Poll::Ready(3));
    let w = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(&w);
    let mut f = std::pin::pin!(f);
    println!("{:?}", std::future::Future::poll(f.as_mut(), &mut cx));
}
