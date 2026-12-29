trait Readable {
    type Target;
}
trait Writable: Readable {
    fn set(&self) -> u32
    where
        Self::Target: 'static;
}
struct Slot<T>(T);
struct Wrap<W>(W);
impl<T> Readable for Slot<T> {
    type Target = T;
}
impl<W: Readable> Readable for Wrap<W> {
    type Target = W::Target;
}
impl<W> Writable for Wrap<W>
where
    W: Readable,
{
    fn set(&self) -> u32
    where
        W::Target: 'static,
    {
        7
    }
}
fn main() {
    println!("{}", Wrap(Slot(5)).set())
}
