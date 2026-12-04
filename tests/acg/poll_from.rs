// std's `impl<T> From<T> for Poll<T>`: `Ok(()).into()` as a poll fn's result
use std::task::Poll;
use std::io;
fn done() -> Poll<io::Result<()>> {
    Ok(()).into()
}
fn num(x: u8) -> Poll<u8> {
    Poll::from(x)
}
fn main() {
    println!("{:?} {:?}", done().is_ready(), num(3));
    let p: Poll<&str> = "a".into();
    println!("{p:?}");
}
