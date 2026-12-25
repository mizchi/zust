use std::borrow::Borrow;
use std::marker::PhantomData;
struct Lines<D, C>(PhantomData<D>, Vec<C>);
struct Element<D, C>(PhantomData<D>, C);
impl<D, C> Iterator for Lines<D, C> {
    type Item = Element<D, C>;
    fn next(&mut self) -> Option<Self::Item> {
        self.1.pop().map(|c| Element(PhantomData, c))
    }
}
impl<D, C> Lines<D, C> {
    fn new<I: IntoIterator<Item = C>>(i: I) -> Self {
        Lines(PhantomData, i.into_iter().collect())
    }
}
trait Draw<D, Mapper = ()> {
    fn get(&self) -> i32;
}
impl<D> Draw<D> for Element<D, i32> {
    fn get(&self) -> i32 {
        self.1
    }
}
struct Chart<D>(D);
impl<D> Chart<D> {
    fn draw<E, R, S>(&self, s: S) -> i32
    where
        E: Draw<D>,
        R: Borrow<E>,
        S: IntoIterator<Item = R>,
    {
        s.into_iter().map(|x| x.borrow().get()).sum()
    }
}
fn main() {
    let chart = Chart(5u32);
    println!("{}", chart.draw(Lines::new(vec![3i32, 4i32])));
}
