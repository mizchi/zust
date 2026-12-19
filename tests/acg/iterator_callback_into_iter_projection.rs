trait Stream {
    type Item;
    fn next(&mut self) -> Option<Self::Item>;
}

struct Iter<I>(I);
impl<I: Iterator> Stream for Iter<I> {
    type Item = I::Item;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
}

fn iter<I: IntoIterator>(source: I) -> Iter<I::IntoIter> {
    Iter(source.into_iter())
}

trait StreamExt: Stream {
    fn apply<F, T>(mut self, f: F) -> T
    where
        Self: Sized,
        F: FnOnce(Self::Item) -> T,
    {
        f(self.next().unwrap())
    }
}
impl<S: Stream> StreamExt for S {}

fn request(id: u32) -> u32 {
    id + 40
}

fn main() {
    let result = iter(1..=4).apply(request);
    assert_eq!(result, 41);
    assert_eq!(iter(vec![2, 3]).apply(request), 42);
}
