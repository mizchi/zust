trait Once<T: ?Sized, A, R>: 'static {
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
struct Wrapper<T: ?Sized>(Box<T>);
impl<T: ?Sized> Wrapper<T> {
    fn wrap<F, A, R>(f: F) -> Self
    where
        F: Once<T, A, R> + std::panic::UnwindSafe,
    {
        Wrapper(f.convert())
    }
}
type Callback<T> = Wrapper<dyn FnMut(T) -> Result<(), String>>;
struct State<T, E> {
    callbacks: Option<(Callback<T>, Callback<E>)>,
}
struct Future<T, E>(std::rc::Rc<std::cell::RefCell<State<T, E>>>);
struct Promise<T, E>(T, E);
impl<T, E> Promise<T, E> {
    fn then<R>(
        &self,
        _: &Wrapper<dyn FnMut(T) -> Result<R, String>>,
        _: &Wrapper<dyn FnMut(E) -> Result<R, String>>,
    ) {
    }
}
fn run<T: 'static, E: 'static>(js: Promise<T, E>) -> Future<T, E> {
    let state = std::rc::Rc::new(std::cell::RefCell::new(State::<T, E> { callbacks: None }));
    let resolve = { Wrapper::wrap(move |_: T| Ok(())) };
    let reject = { Wrapper::wrap(move |_: E| Ok(())) };
    js.then(&resolve, &reject);
    state.borrow_mut().callbacks = Some((resolve, reject));
    Future(state)
}
fn main() {
    let f = run(Promise(1, true));
    let (mut resolve, mut reject) = f.0.borrow_mut().callbacks.take().unwrap();
    println!("{} {}", (resolve.0)(1).is_ok(), (reject.0)(false).is_ok());
}
