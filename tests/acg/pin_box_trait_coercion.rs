use std::pin::Pin;

struct Hint(u32);
trait Body {
    type Data;
    fn size_hint(&self) -> Hint { Hint(1) }
}

struct Bytes(u32);
impl Body for Bytes {
    type Data = u8;
    fn size_hint(&self) -> Hint { Hint(self.0) }
}

struct BoxBody<D> {
    inner: Pin<Box<dyn Body<Data = D> + Send + Sync>>,
}

impl<D> Body for BoxBody<D> {
    type Data = D;
    fn size_hint(&self) -> Hint { self.inner.size_hint() }
}

fn main() {
    let pinned: Pin<Box<dyn Body<Data = u8> + Send + Sync>> = Box::pin(Bytes(42));
    let body = BoxBody::<u8> { inner: pinned };
    println!("{}", body.size_hint().0);
}
