use std::marker::PhantomData;
struct Context(u32);
struct Callback<A, R>(PhantomData<(A, R)>);
struct Marker<M>(PhantomData<M>);
trait SuperInto<O, M = ()> {
    fn super_into(self) -> O;
}
impl<T, O, M> SuperInto<O, M> for T
where
    O: SuperFrom<T, M>,
{
    fn super_into(self) -> O {
        O::super_from(self)
    }
}
trait SuperFrom<I, M = ()> {
    fn super_from(i: I) -> Self;
}

impl<T, O> SuperFrom<T, ()> for O
where
    O: From<T>,
{
    fn super_from(i: T) -> O {
        O::from(i)
    }
}
trait Spawn<M, R = ()>: Sized {}
impl<R> Spawn<(), R> for R {}
impl<F: FnMut(A) -> S + 'static, A: 'static, S: Spawn<M, R> + 'static, R: 'static, M>
    SuperFrom<F, Marker<M>> for Callback<A, R>
{
    fn super_from(_: F) -> Self {
        Callback(PhantomData)
    }
}
struct Builder;
impl Builder {
    fn fallback<M>(self, cb: impl SuperInto<Callback<Context, u32>, M>) -> u32 {
        let _c = cb.super_into();
        42
    }
}
struct Zero<M>(PhantomData<M>);
impl<F: FnMut() -> S + 'static, S: Spawn<M, R> + 'static, R: 'static, M> SuperFrom<F, Zero<M>>
    for Callback<(), R>
{
    fn super_from(_: F) -> Self {
        Callback(PhantomData)
    }
}
fn get(ctx: Context) -> u32 {
    ctx.0
}
fn main() {
    println!(
        "{} {} {}",
        Builder.fallback(|_| 4u32),
        Builder.fallback(|ctx: Context| ctx.0),
        Builder.fallback(get)
    );
}
