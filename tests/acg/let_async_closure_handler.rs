// A handler closure bound by `let` before it is passed, `let hi = || async { "hi" }; get(hi)` (axum's form): the
// impl's `Fut: Send` holds for its async block, which cannot suspend and holds only the closure's inputs and
// captures. Of two impls told apart by the closure's argument count, `FnOnce() -> Fut` is no `|x: u32| ..`'s
use std::future::Future;
use std::sync::Arc;

trait Handler<T, S> {
    fn call(self, state: S) -> u8;
}

impl<F, Fut, Res, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Res> + Send,
    Res: ToString,
{
    fn call(self, _state: S) -> u8 {
        1
    }
}

impl<F, Fut, Res, S, A> Handler<((), A), S> for F
where
    F: FnOnce(A) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = Res> + Send,
    Res: ToString,
    A: Default + Send,
{
    fn call(self, _state: S) -> u8 {
        2
    }
}

fn get<H: Handler<T, ()>, T>(h: H) -> u8 {
    h.call(())
}

fn main() {
    let hi = || async { "hi" };
    let plus = |x: u32| async move { x + 1 };
    let again = hi;
    println!("{} {} {}", get(hi), get(plus), get(again));
    println!("{} {}", get(|| async { 'c' }), get(|x: u8| async move { x }));
    let n = 5u32;
    let shared = Arc::new(String::from("s"));
    let count = move || async move { n };
    let add = move |x: u32| async move { x + n };
    let text = move || async move { shared.len() };
    println!("{} {} {} {}", get(count), get(add), get(text), get(move || async move { n * 2 }));
}
