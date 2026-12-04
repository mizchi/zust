// `?` of a Result in a fn that returns `Poll<Option<T>>`: no Result to give the error to
use std::task::Poll;
fn f(r: Result<u8, String>) -> Poll<Option<u8>> {
    let x = r?;
    Poll::Ready(Some(x))
}
fn main() {
    let _ = f(Ok(1));
}
