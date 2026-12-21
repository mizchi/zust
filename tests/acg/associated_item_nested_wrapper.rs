trait Stream {
    type Item;
}
struct Frame<D>(D);
struct SyncStream<S>(S);
impl<S: Stream> Stream for SyncStream<S> {
    type Item = S::Item;
}
struct StreamBody<S>(S);
impl<S> StreamBody<S> {
    fn new(stream: S) -> Self {
        Self(stream)
    }
}
trait Body {
    type Data;
    type Error;
}
impl<S, D, E> Body for StreamBody<S>
where
    S: Stream<Item = Result<Frame<D>, E>>,
{
    type Data = D;
    type Error = E;
}
struct BoxBody<D, E>(Option<D>, Option<E>);
trait BodyExt: Body {
    fn boxed(self) -> BoxBody<Self::Data, Self::Error>
    where
        Self: Sized,
    {
        BoxBody(None, None)
    }
}
impl<T: Body> BodyExt for T {}
struct Source;
impl Stream for Source {
    type Item = Result<Frame<u16>, u8>;
}
enum Inner {
    Streaming(BoxBody<u16, u8>),
}
fn stream<S>(s: S) -> Inner
where
    S: Stream<Item = Result<Frame<u16>, u8>>,
{
    let body = BodyExt::boxed(StreamBody::new(SyncStream(s)));
    Inner::Streaming(body)
}
fn main() {
    let _ = stream(Source);
    println!("ok");
}
