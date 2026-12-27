struct Empty;
trait Hot<A, M> {
    type Return;
    fn call_it(&mut self, args: A) -> Self::Return;
}
impl<F, R> Hot<(), Empty> for F
where
    F: FnMut() -> R,
{
    type Return = R;
    fn call_it(&mut self, _: ()) -> R {
        self()
    }
}
impl<F, P, R> Hot<(P,), ()> for F
where
    F: FnMut(P) -> R,
{
    type Return = R;
    fn call_it(&mut self, args: (P,)) -> R {
        self(args.0)
    }
}
struct Holder<A, M, F: Hot<A, M>> {
    f: F,
    _p: std::marker::PhantomData<(A, M)>,
}
impl<A, M, F: Hot<A, M>> Holder<A, M, F> {
    fn ptr(&self) -> usize {
        <F as Hot<A, M>>::call_it as *const () as usize
    }
}
fn addr<A, M, F: Hot<A, M>>(f: F) -> bool {
    Holder::<A, M, F> {
        f,
        _p: std::marker::PhantomData,
    }
    .ptr()
        != 0
}
fn zero() -> u32 {
    1
}
fn one(x: u8) -> u32 {
    x as u32
}
fn main() {
    println!(
        "{} {}",
        addr::<(), Empty, _>(zero),
        addr::<(u8,), (), _>(one)
    );
}
