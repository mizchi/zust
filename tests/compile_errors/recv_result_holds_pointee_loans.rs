// A `&self` method whose result names no lifetime still holds what the receiver points to: a `T` borrowed from a
// local that is dropped before the result is used is E0597
use std::cell::Cell;
use std::sync::Arc;
struct S<T> { v: Cell<Option<T>> }
impl<T> S<T> { fn take(&self) -> Option<T> { self.v.take() } }
struct R<T> { inner: Option<Arc<S<T>>> }
fn main() {
    let x;
    {
        let s = String::from("hi");
        let mut r = R { inner: Some(Arc::new(S { v: Cell::new(Some(s.as_str())) })) };
        let i = r.inner.as_ref().unwrap();
        x = i.take();
        r.inner = None;
    }
    println!("{:?}", x);
}
