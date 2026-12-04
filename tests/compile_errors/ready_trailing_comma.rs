// std's `ready!` takes one expression, without a trailing comma
use std::task::{ready, Poll};
fn f(p: Poll<u8>) -> Poll<u8> {
    let x = ready!(p,);
    Poll::Ready(x)
}
fn main() {
    let _ = f(Poll::Ready(1));
}
