// A struct's parameter from a bound's associated type, `B: Body<Data = Bytes>` given `Empty::new()` (axum-core's
// `Body::empty`): `Empty<D>`'s `type Data = D`
use std::marker::PhantomData;
trait Body {
    type Data;
    fn size(&self) -> usize;
}
struct Empty<D> {
    _p: PhantomData<fn() -> D>,
}
impl<D> Empty<D> {
    fn new() -> Self {
        Empty { _p: PhantomData }
    }
}
impl<D> Body for Empty<D> {
    type Data = D;
    fn size(&self) -> usize {
        std::mem::size_of::<D>()
    }
}
struct Full<D>(D);
impl<D> Body for Full<D> {
    type Data = D;
    fn size(&self) -> usize {
        std::mem::size_of::<D>() + 100
    }
}
struct Bytes(u64, u64);
struct MyBody(usize);
impl MyBody {
    fn new<B: Body<Data = Bytes>>(b: B) -> Self {
        MyBody(b.size())
    }
    fn empty() -> Self {
        Self::new(Empty::new())
    }
}
fn main() {
    println!("{} {}", MyBody::empty().0, MyBody::new(Full(Bytes(1, 2))).0);
}
