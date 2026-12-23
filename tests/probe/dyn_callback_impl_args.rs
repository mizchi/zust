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
fn catch(f: &mut Handler<dyn FnMut(u32)>) {
    (f.0)(32);
}
fn main() {
    let mut f = Handler::once(|x| println!("{}", x));
    catch(&mut f);
}
