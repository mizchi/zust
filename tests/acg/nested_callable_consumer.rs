trait Consumer<T> {
    fn full(&self) -> bool;
    type Result;
    fn consume(self, t: T) -> Self::Result;
}
struct List;
impl<T> Consumer<T> for List {
    fn full(&self) -> bool {
        false
    }
    type Result = Vec<T>;
    fn consume(self, t: T) -> Self::Result {
        vec![t]
    }
}
struct MapConsumer<'f, C, F> {
    base: C,
    op: &'f F,
}
impl<'f, T, R, C, F> Consumer<T> for MapConsumer<'f, C, F>
where
    C: Consumer<F::Output>,
    F: Fn(T) -> R,
{
    fn full(&self) -> bool {
        self.base.full()
    }
    type Result = C::Result;
    fn consume(self, t: T) -> Self::Result {
        self.base.consume((self.op)(t))
    }
}
trait Par: Sized {
    type Item;
    fn drive<C: Consumer<Self::Item>>(self, c: C) -> C::Result;
}
struct Single(u8);
impl Par for Single {
    type Item = u8;
    fn drive<C: Consumer<Self::Item>>(self, c: C) -> C::Result {
        assert!(!c.full());
        c.consume(self.0)
    }
}
struct Map<I, F>(I, F);
impl<I, F, R> Par for Map<I, F>
where
    I: Par,
    F: Fn(I::Item) -> R,
{
    type Item = F::Output;
    fn drive<C: Consumer<Self::Item>>(self, c: C) -> C::Result {
        let m = MapConsumer {
            base: c,
            op: &self.1,
        };
        self.0.drive(m)
    }
}
fn main() {
    let m = Map(Single(7), |x: u8| x as u16);
    let v: Vec<u16> = m.drive(List);
    println!("{:?}", v);
}
