use std::vec::{Drain, IntoIter};

trait Left {
    fn left(&self) -> usize;
}

impl<T> Left for IntoIter<T> {
    fn left(&self) -> usize { self.as_slice().len() }
}

impl<T> Left for Drain<'_, T> {
    fn left(&self) -> usize { self.as_slice().len() + 10 }
}

fn main() {
    let mut values = vec![1u32, 2, 3, 4];
    let mut drain = values.drain(1..3);
    println!("{} {} {} {}", drain.left(), drain.next_back().unwrap(), drain.next().unwrap(), drain.len());
    drop(drain);
    let mut iter = values.into_iter();
    println!("{} {} {}", iter.left(), iter.next().unwrap(), iter.next().unwrap());
}
