trait Promising {
    type Resolution;
}
struct Value;
impl Promising for Value {
    type Resolution = Value;
}
struct Function<F>(F);
trait Args<F> {}
impl<T> Args<fn(T)> for (&T,) {}
impl<F> Function<F> {
    fn call<A: Args<F>>(&self, _: A) {}
}
struct Promise<T = Value>(Option<T>);
impl Promise {
    fn new_typed<T: Promising>(
        cb: &mut dyn FnMut(Function<fn(T)>, Function<fn(Value)>),
    ) -> Promise<T::Resolution> {
        fn take<T>(_: T) {}
        cb(Function(take::<T>), Function(take::<Value>));
        Promise(None)
    }
}
fn consume<F: std::future::Future<Output = ()>>(_: F) {}
fn from<F: std::future::Future<Output = Result<Value, Value>> + 'static>(value: F) -> Promise {
    let mut data = Some(value);
    Promise::new_typed(&mut move |resolve, reject| {
        let item = data.take().unwrap();
        consume(async move {
            match item.await {
                Ok(v) => resolve.call((&v,)),
                Err(v) => reject.call((&v,)),
            }
        })
    })
}
fn main() {
    println!("{}", from(async { Ok(Value) }).0.is_none());
}
