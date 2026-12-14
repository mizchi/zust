use std::collections::LinkedList;

enum Either<L, R> {
    Left(L),
    Right(R),
}

impl<L: Iterator, R: Iterator<Item = L::Item>> Iterator for Either<L, R> {
    type Item = L::Item;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Either::Left(left) => left.next(),
            Either::Right(right) => right.next(),
        }
    }
}

fn total<T, F: FnMut(&T) -> usize>(input: &Either<Vec<T>, LinkedList<Vec<T>>>, f: F) -> usize {
    let items = match input {
        Either::Left(items) => Either::Left(items.iter()),
        Either::Right(items) => Either::Right(items.iter().flatten()),
    };
    items.map(f).sum()
}

fn main() {
    let direct = Either::Left(vec![1usize, 2]);
    let mut list = LinkedList::new();
    list.push_back(vec![1usize]);
    list.push_back(vec![]);
    list.push_back(vec![2, 3]);
    println!("{} {}", total(&direct, |x| *x), total(&Either::Right(list), |x| *x));
}
