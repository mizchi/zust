trait Body {
    type Data;
    type Error;
}
trait BodyExt: Body {
    fn map_err(self, _: u8) -> i32
    where
        Self: Sized,
    {
        1
    }
}
impl<T: Body + ?Sized> BodyExt for T {}
use std::future::Future;
trait TryFuture: Future {}
impl<F, T, E> TryFuture for F where F: ?Sized + Future<Output = Result<T, E>> {}
trait TryFutureExt: TryFuture {
    fn map_err(self, _: u8) -> i32
    where
        Self: Sized,
    {
        3
    }
}
impl<F: ?Sized + TryFuture> TryFutureExt for F {}
trait Stream {
    type Item;
}
trait TryStream: Stream {
    type Ok;
    type Error;
}
impl<S, T, E> TryStream for S
where
    S: ?Sized + Stream<Item = Result<T, E>>,
{
    type Ok = T;
    type Error = E;
}
trait TryStreamExt: TryStream {
    fn map_err(self, _: u8) -> i32
    where
        Self: Sized,
    {
        2
    }
}
impl<T: TryStream + ?Sized> TryStreamExt for T {}
struct DataStream<B>(B);
impl<B: Body> Stream for DataStream<B> {
    type Item = Result<B::Data, B::Error>;
}
struct A;
impl Body for A {
    type Data = ();
    type Error = ();
}
fn main() {
    println!("{}", DataStream(A).map_err(1));
}
