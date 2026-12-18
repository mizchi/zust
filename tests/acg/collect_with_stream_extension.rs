trait StreamLike {
    type Item;
}

trait StreamExtras: StreamLike {
    fn collect<C>(self) -> C
    where
        Self: Sized,
        C: Default + Extend<Self::Item>,
    {
        C::default()
    }
}
impl<S: StreamLike> StreamExtras for S {}

struct TestStream;
impl StreamLike for TestStream {
    type Item = u8;
}

struct Bag<T>(Vec<T>);
impl<T> FromIterator<T> for Bag<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Bag(items.into_iter().collect())
    }
}

fn gather<I: Iterator<Item = u8>>(iter: I) -> Bag<u8> {
    iter.collect::<Bag<_>>()
}

trait CollectExt {
    fn collect(&self) -> Bag<u8>;
}

struct Source(u8);
impl CollectExt for Source {
    fn collect(&self) -> Bag<u8> {
        Bag(vec![self.0])
    }
}

struct Wrapped<T>(T);
impl<T> std::ops::Deref for Wrapped<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

fn main() {
    let bag = gather([1u8, 2, 3].into_iter());
    println!("{:?}", bag.0);
    let empty: Vec<u8> = TestStream.collect();
    assert!(empty.is_empty());
    let wrapped = Wrapped(Wrapped(Source(42)));
    let collected: Bag<u8> = wrapped.collect();
    assert_eq!(collected.0, vec![42]);
}
