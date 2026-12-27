use std::marker::PhantomData;
struct Seal;
struct Local;
trait Read {
    type Target: ?Sized;
    fn get(&self) -> &Self::Target;
}
struct Data(u32);
impl Read for Data {
    type Target = u32;
    fn get(&self) -> &u32 {
        &self.0
    }
}
trait Storage<T> {}
impl<T> Storage<T> for Local {}
struct CopyValue<T, S: 'static = Local> {
    v: T,
    marker: PhantomData<S>,
}
impl<T, S: Storage<T> + 'static> CopyValue<T, S> {
    fn new_maybe_sync(v: T) -> Self
    where
        T: 'static,
    {
        Self {
            v,
            marker: PhantomData,
        }
    }
}
trait Boxed<T: ?Sized>: Storage<Box<Self::DynReadable<Seal>>> + 'static {
    type DynReadable<M>: Read<Target = T> + ?Sized;
}
trait Create<R: Read>: Boxed<R::Target> + 'static {
    fn new_readable(r: R, seal: Seal) -> Box<Self::DynReadable<Seal>>;
}
impl<T: 'static + ?Sized> Boxed<T> for Local {
    type DynReadable<M> = dyn Read<Target = T>;
}
impl<R: Read + 'static> Create<R> for Local
where
    R::Target: 'static,
{
    fn new_readable(r: R, _: Seal) -> Box<Self::DynReadable<Seal>> {
        Box::new(r)
    }
}
struct Sig<T: ?Sized, S: Boxed<T> = Local> {
    value: CopyValue<Box<S::DynReadable<Seal>>, S>,
}
impl<T: 'static + ?Sized, S: Boxed<T>> Sig<T, S> {
    fn new_maybe_sync<R>(value: R) -> Self
    where
        S: Create<R>,
        R: Read<Target = T>,
    {
        Self {
            value: CopyValue::new_maybe_sync(S::new_readable(value, Seal)),
        }
    }
}
fn main() {
    let value: Sig<u32, Local> = Sig::new_maybe_sync(Data(3));
    println!("{}", value.value.v.get());
}
