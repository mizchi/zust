trait Spawn<M, R = ()>: Sized {
    fn spawn(self) -> R;
}
impl<R> Spawn<(), R> for R {
    fn spawn(self) -> R {
        self
    }
}
struct Later;
impl<F: std::future::Future<Output = ()> + 'static> Spawn<Later> for F {
    fn spawn(self) {}
}
impl Spawn<()> for Result<(), Error> {
    fn spawn(self) {}
}
struct Inner<A, R> {
    callback: Box<dyn FnMut(A) -> R>,
}
struct Cell<T>(T);
fn store<T>(x: T) -> Cell<T> {
    Cell(x)
}
struct Callback<A, R = ()> {
    slot: Cell<Option<Inner<A, R>>>,
}
impl<A: 'static, R: 'static> Callback<A, R> {
    fn new<T: Spawn<M, R>, M>(mut f: impl FnMut(A) -> T + 'static) -> Self {
        let slot = store(Some(Inner {
            callback: Box::new(move |event: A| f(event).spawn()),
        }));
        Self { slot }
    }
    fn call(&mut self, arg: A) -> R {
        (self.slot.0.as_mut().unwrap().callback)(arg)
    }
}
struct Val(u32);
struct Error;
type Element = Result<Val, Error>;
fn val(x: Val) -> Element {
    Ok(x)
}
fn main() {
    let mut h: Callback<Val, Element> = Callback::new(val);
    println!(
        "{}",
        match h.call(Val(42)) {
            Ok(v) => v.0,
            _ => 0,
        }
    );
    let mut c: Callback<Val, Result<(), Error>> =
        Callback::new(|_: Val| -> Result<(), Error> { Err(Error) });
    println!("{}", c.call(Val(13)).is_err());
    let mut unit: Callback<Val, ()> =
        Callback::new::<_, ()>(|_: Val| -> Result<(), Error> { Ok(()) });
    unit.call(Val(13));
}
