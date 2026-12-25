trait Once<T: ?Sized, A, R> {}
impl<F, R> Once<dyn FnMut() -> R, (), R> for F where F: FnOnce() -> R {}
impl<F, A, R> Once<dyn FnMut(A) -> R, (A,), R> for F where F: FnOnce(A) -> R {}
struct Closure<T: ?Sized>(std::marker::PhantomData<T>);
impl<T: ?Sized> Closure<T> {
    fn once<F, A, R>(_: F) -> Self
    where
        F: Once<T, A, R>,
    {
        Self(std::marker::PhantomData)
    }
}
struct Timeout {
    f: Option<Closure<dyn FnMut()>>,
}
fn new<F: 'static + FnOnce()>(callback: F) -> Timeout {
    let closure = Closure::once(callback);
    Timeout { f: Some(closure) }
}
fn main() {
    let t = new(|| {});
    println!("{}", t.f.is_some());
}
