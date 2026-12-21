use std::future::Future;
use std::pin::Pin;
type E = Box<dyn std::error::Error + Send + Sync>;
enum M<T> {
    A(T),
    B(T),
}
type F<T> = Pin<Box<dyn Future<Output = Result<M<T>, E>> + Send>>;
struct Connecting<T>(F<T>);
fn err<T>(e: E) -> Connecting<T> {
    Connecting(Box::pin(async { Err(e) }))
}
fn main() {
    let _f = err::<u8>("failed".into());
    println!("ok");
}
