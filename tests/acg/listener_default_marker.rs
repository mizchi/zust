use std::future::Future;
use std::marker::PhantomData;

trait Dispatch<M, Output = ()>: Sized {
    fn dispatch(self) -> Output;
}

impl<T> Dispatch<(), T> for T {
    fn dispatch(self) -> T {
        println!("immediate");
        self
    }
}

struct Later;
impl<F: Future<Output = ()> + 'static> Dispatch<Later> for F {
    fn dispatch(self) {
        println!("deferred");
    }
}

fn send<M, R: Dispatch<M>>(value: R) {
    value.dispatch();
}

struct Marker<M>(PhantomData<M>);
struct Listener<T>(PhantomData<T>);

trait Register<F, M = ()> {
    fn register(handler: F) -> Self;
}

impl<F, M, T, R> Register<F, Marker<M>> for Listener<T>
where
    F: FnMut(T) -> R + 'static,
    T: 'static,
    R: Dispatch<M> + 'static,
{
    fn register(_: F) -> Self {
        Listener(PhantomData)
    }
}

trait IntoListener<L, M> {
    fn convert(self) -> L;
}

impl<F, L, M> IntoListener<L, M> for F
where
    L: Register<F, M>,
{
    fn convert(self) -> L {
        L::register(self)
    }
}

fn listen<M>(handler: impl IntoListener<Listener<i32>, M>) -> Listener<i32> {
    handler.convert()
}

fn main() {
    send(());
    send(async {});
    listen(|_: i32| ());
    listen(|_: i32| async {});
}
