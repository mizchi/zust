// A handler closure that clones its captured state before its async block (axum's way to share state): `move || {
// let state = state.clone(); async move { .. } }`. The impl's `Fut: Send` holds for the async block, which cannot
// suspend and holds only the closure's inputs and the clones of its captures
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

struct State {
    name: String,
}

fn main() {
    let state = Arc::new(State { name: String::from("app") });
    let name = String::from("n");
    let hi = move || {
        let state = state.clone();
        async move { state.name.len() }
    };
    let echo = move |x: u32| {
        let name = name.clone();
        let again = name.clone();
        async move { format!("{name}{again}{x}") }
    };
    let shared = Arc::new(7u8);
    println!("{} {}", get(hi), get(echo));
    println!("{}", get(move || { let shared = Arc::clone(&shared); async move { *shared } }));
}
