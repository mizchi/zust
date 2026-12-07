trait ParallelIterator {
    type Item;
}

trait Consumer<Item> {
    type Result;
    fn consume(self) -> Self::Result;
}

trait IndexedParallelIterator: ParallelIterator {
    fn drive<C>(self, consumer: C) -> C::Result
    where
        C: Consumer<Self::Item>;
}

fn bridge<I, C>(_: I, consumer: C) -> C::Result
where
    I: IndexedParallelIterator,
    C: Consumer<I::Item>,
{
    consumer.consume()
}

struct IntoIter<T, const N: usize>([T; N]);

impl<T: Send, const N: usize> ParallelIterator for IntoIter<T, N> {
    type Item = T;
}

impl<T: Send, const N: usize> IndexedParallelIterator for IntoIter<T, N> {
    fn drive<C>(self, consumer: C) -> C::Result
    where
        C: Consumer<Self::Item>,
    {
        bridge(self, consumer)
    }
}

trait Folder {
    type Result;
}

struct Counter;
impl Folder for Counter {
    type Result = i16;
}
impl Consumer<u8> for Counter {
    type Result = usize;
    fn consume(self) -> usize { 3 }
}

impl Consumer<u16> for Counter {
    type Result = u64;
    fn consume(self) -> u64 { 42 }
}

fn main() {
    println!("{}", IntoIter([1u8, 2, 3]).drive(Counter));
}
