struct Handler<T: ?Sized>(Box<T>);
trait ToCallback<T: ?Sized, A, R> {
    fn make(self) -> Box<T>;
}
impl<F, A, R> ToCallback<dyn FnMut(A) -> R, (A,), R> for F
where
    F: FnOnce(A) -> R + 'static,
{
    fn make(self) -> Box<dyn FnMut(A) -> R> {
        let mut f = Some(self);
        Box::new(move |a| f.take().unwrap()(a))
    }
}
impl<T: ?Sized> Handler<T> {
    fn once<F, A, R>(f: F) -> Self
    where
        F: ToCallback<T, A, R>,
    {
        Handler(f.make())
    }
}
struct Promise<E>(E);
impl<E: 'static> Promise<E> {
    fn catch(&self, f: &Handler<dyn FnMut(E)>) -> Self
    where
        E: Copy,
    {
        let _ = f;
        Self(self.0)
    }
}
fn main() {
    let promise = Promise(32u32);
    let f = Handler::once(|_| {});
    let _ = promise.catch(&f);
    println!("{}", promise.0);
}
trait Alt<T: ?Sized, A, R> {
    fn make(self) -> Box<T>;
}
impl<F, A, R> Alt<dyn FnMut(A) -> R, (A,), R> for F
where
    F: FnOnce(A) -> R + 'static,
{
    fn make(self) -> Box<dyn FnMut(A) -> R> {
        unreachable!()
    }
}
