use std::future::Future;
trait Handler<T, S> {
    fn call(self, state: S) -> u32;
}
impl<F, S, Fut, Res> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Res> + Send,
{
    fn call(self, _: S) -> u32 {
        let _ = self();
        42
    }
}
fn get<H: Handler<T, ()>, T>(h: H) -> u32 {
    h.call(())
}
fn main() {
    let s = String::from("a");
    let hi = move || {
        let s = s.clone();
        async move { s }
    };
    println!("{}", get(hi));
}
