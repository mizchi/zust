use std::future::Future;
use std::pin::Pin;
trait Tr {
    fn f(self) -> Pin<Box<dyn Future<Output = u8> + Send>>;
}
impl<F: FnOnce() -> u8 + Send + 'static> Tr for F {
    fn f(self) -> Pin<Box<dyn Future<Output = u8> + Send>> {
        Box::pin(async move { self() })
    }
}
fn main() {
    let _ = (|| 1u8).f();
    println!("ok");
}
