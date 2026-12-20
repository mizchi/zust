use std::future::ready;
fn ok() -> std::future::Ready<Result<u8, ()>> {
    ready(Ok(7))
}
fn main() {
    println!("{:?}", ok().into_inner());
}
