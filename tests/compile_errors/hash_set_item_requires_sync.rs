use std::collections::HashSet;

trait ParallelIterator {
    type Item: Send;
}

trait IntoParallelIterator {
    type Item: Send;
}

impl<T: ParallelIterator> IntoParallelIterator for T {
    type Item = T::Item;
}

impl<'a, T: Send, S> IntoParallelIterator for &'a HashSet<T, S> {
    type Item = <&'a HashSet<T, S> as IntoIterator>::Item;
}

fn main() {}
