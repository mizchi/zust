use std::future::Future;

trait Handler<T, S> {
    fn call(self, state: S) -> u8;
}

impl<F, Fut, Res, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Res> + Send,
    Res: ToString,
{
    fn call(self, _state: S) -> u8 {
        1
    }
}

fn get<H: Handler<T, ()>, T>(h: H) -> u8 {
    h.call(())
}

fn main() {
    println!("{}", get(|| async { "hi" }));
    let hi = || async { "hi" };
    println!("{}", get(hi));
}
