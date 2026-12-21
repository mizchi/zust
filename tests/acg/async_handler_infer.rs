use std::future::Future;
trait Handler<T, S> {}
trait FromRequest<S, M> {}
struct Via;
struct Path(u32);
impl<T, S> FromRequest<S, Via> for T
where
    T: FromParts<S>,
    S: Send + Sync,
{
}
trait FromParts<S> {}
impl<S: Send + Sync> FromParts<S> for Path {}
trait Resp {}
impl Resp for &'static str {}
impl Resp for u32 {}
impl<F, Fut, Res, S> Handler<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    Res: Resp,
{
}
impl<F, Fut, Res, S, M, A> Handler<(M, A), S> for F
where
    F: FnOnce(A) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    Res: Resp,
    S: Send + Sync,
    A: FromRequest<S, M> + Send,
{
}
fn get<H: Handler<T, S>, T, S>(h: H) -> (i32, Option<S>) {
    (0, None)
}
async fn user(n: Path) -> u32 {
    n.0
}
fn main() {
    let x: (i32, Option<()>) = get(|| async { "hi" });
    let y: (i32, Option<()>) = get(user);
    let hi = || async { "hi" };
    let z: (i32, Option<()>) = get(hi);
    assert_eq!(z.0, 0);
    println!("{} {}", x.0, y.0);
}
struct Marker;
impl<T: Resp, S> Handler<Marker, S> for T {}
