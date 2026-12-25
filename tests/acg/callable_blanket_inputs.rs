trait Once<T: ?Sized, A, R>: 'static {
    fn convert(self) -> Box<T>;
}
trait Abort<T: ?Sized, A, R>: 'static {
    fn convert(self) -> Box<T>;
}
impl<F, A, R> Once<dyn FnMut(A) -> R, (A,), R> for F
where
    F: FnOnce(A) -> R + 'static,
{
    fn convert(self) -> Box<dyn FnMut(A) -> R> {
        let mut f = Some(self);
        Box::new(move |x| (f.take().unwrap())(x))
    }
}
impl<F, A, R> Abort<dyn FnMut(A) -> R, (A,), R> for F
where
    F: FnOnce(A) -> R + 'static,
{
    fn convert(self) -> Box<dyn FnMut(A) -> R> {
        panic!()
    }
}
struct Borrowed<T>(T);
impl<F, A, R> Once<dyn FnMut(&A) -> R, Borrowed<A>, R> for F
where
    F: FnOnce(&A) -> R + 'static,
{
    fn convert(self) -> Box<dyn FnMut(&A) -> R> {
        panic!()
    }
}
struct Wrapper<T: ?Sized>(Box<T>);
impl<T: ?Sized> Wrapper<T> {
    fn wrap<F, A, R>(f: F) -> Self
    where
        F: Once<T, A, R> + std::panic::UnwindSafe,
    {
        Wrapper(f.convert())
    }
}
fn main() {
    let mut job = Wrapper::<dyn FnMut(i32) -> i32>::wrap::<_, (i32,), i32>(|_| 42);
    println!("{}", (job.0)(0));
}
