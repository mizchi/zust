trait IntoHandler<O, M> {}
trait FromHandler<F, M> {}
impl<F, O, M> IntoHandler<O, M> for F where O: FromHandler<F, M> {}
impl<F, O> FromHandler<F, ()> for O where O: From<F> {}
struct Handler;
struct Marker;
impl<F: FnMut(u8) -> u32> FromHandler<F, Marker> for Handler {}
impl<F: FnMut(u8) -> u32> From<F> for Handler {
    fn from(_: F) -> Self {
        Handler
    }
}
fn install<M>(_: impl IntoHandler<Handler, M>) {}
fn main() {
    install(|_| 1u32);
}
