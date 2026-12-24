use std::future::Future;
struct Json<T>(T);
struct Via;
struct Parts;
trait FromRequest<S, M = Via> {}
trait FromParts<S> {}
impl<T, S> FromRequest<S, Parts> for T where T: FromParts<S> {}
impl<T, S> FromRequest<S> for Json<T> {}
trait Handler<T, S> {
    fn code() -> u32;
}
impl<F, Fut, S, Res> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    S: Send + Sync + 'static,
{
    fn code() -> u32 {
        0
    }
}
impl<F, Fut, S, Res, M, Last> Handler<(M, Last), S> for F
where
    F: FnOnce(Last) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    S: Send + Sync + 'static,
    Last: FromRequest<S, M> + Send,
{
    fn code() -> u32 {
        1
    }
}
fn post<H, T, S>(_: H, _: S) -> u32
where
    H: Handler<T, S>,
{
    H::code()
}
fn main() {
    println!(
        "{}",
        post(|Json(v): Json<String>| async move { Json(v) }, ())
    );
}
