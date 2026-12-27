// `I::IntoIter` of `I: IntoIterator` beside a program's trait with an associated type of that name: std's, the bound's
// ("the trait bound `I: PointCollection` is not satisfied (E0277)" before; plotters' PointSeries)
use std::borrow::Borrow;

pub trait PointCollection<'a, C, CM = i32> {
    type Point: Borrow<C> + 'a;
    type IntoIter: IntoIterator<Item = Self::Point>;
    fn point_iter(self) -> Self::IntoIter;
}

pub struct Series<'a, Coord, I: IntoIterator<Item = Coord>, E> {
    items: I::IntoIter,
    make: &'a dyn Fn(Coord) -> E,
}

impl<'a, Coord, I: IntoIterator<Item = Coord>, E> Iterator for Series<'a, Coord, I, E> {
    type Item = E;
    fn next(&mut self) -> Option<E> {
        self.items.next().map(|x| (self.make)(x))
    }
}

impl<'a, Coord, I: IntoIterator<Item = Coord>, E> Series<'a, Coord, I, E> {
    pub fn of<F: Fn(Coord) -> E>(items: I, make: &'a F) -> Self {
        Self {
            items: items.into_iter(),
            make,
        }
    }
}

pub struct Held<I: IntoIterator> {
    items: I::IntoIter,
}

// (called by nothing here)
pub fn held_later<I: IntoIterator>(items: I) -> Held<I> {
    Held { items: items.into_iter() }
}

pub fn held<I: IntoIterator>(items: I) -> Held<I> {
    Held {
        items: items.into_iter(),
    }
}

fn main() {
    println!("{:?}", Series::of(vec![1, 2], &|x| x * 10).collect::<Vec<_>>());
    println!("{:?}", held("ab".chars()).items.rev().collect::<String>());
}
