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

impl<T: Send, S> IntoParallelIterator for HashSet<T, S> {
    type Item = <HashSet<T, S> as IntoIterator>::Item;
}

impl<'a, T: Sync, S> IntoParallelIterator for &'a HashSet<T, S> {
    type Item = <&'a HashSet<T, S> as IntoIterator>::Item;
}

fn read(item: <&HashSet<u32> as IntoIterator>::Item) -> u32 {
    *item
}

fn take(item: <HashSet<u32> as IntoIterator>::Item) -> u32 {
    item
}

fn borrowed(values: &HashSet<u32>) -> <&HashSet<u32> as IntoIterator>::IntoIter {
    values.iter()
}

fn owned(values: HashSet<u32>) -> <HashSet<u32> as IntoIterator>::IntoIter {
    values.into_iter()
}

fn main() {
    let mut values = HashSet::new();
    values.insert(17u32);
    println!("{}", borrowed(&values).next().unwrap());
    println!("{}", owned(values).next().unwrap());
    println!("{} {}", read(&11), take(13));
}
