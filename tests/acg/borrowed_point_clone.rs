use std::borrow::Borrow;

trait Points<'a, C> {
    type Point: Borrow<C> + 'a;
    type Iter: IntoIterator<Item = Self::Point>;
    fn points(self) -> Self::Iter;
}

struct Series(Vec<(u32, u32)>);

impl<'a> Points<'a, (u32, u32)> for &'a Series {
    type Point = &'a (u32, u32);
    type Iter = std::slice::Iter<'a, (u32, u32)>;

    fn points(self) -> Self::Iter {
        self.0.iter()
    }
}

fn draw<S, C: Clone>(series: S) -> Vec<C>
where
    for<'a> &'a S: Points<'a, C>,
{
    series.points().into_iter().map(|x| x.borrow().clone()).collect()
}

fn owned<T: Borrow<C>, C: Clone>(values: Vec<T>) -> Vec<C> {
    values.into_iter().map(|x| x.borrow().clone()).collect()
}

fn main() {
    println!("{:?}", draw(Series(vec![(5, 6), (7, 8)])));
    let v: Vec<u32> = owned(vec![&1u32, &2]);
    println!("{:?}", v);
}
