use std::marker::PhantomData;

trait Consumer<T> {
    type Result;
    fn consume(self, item: T) -> Self::Result;
}

trait Unindexed<T>: Consumer<T> {}

trait Stream {
    type Item;
    fn drive<C: Unindexed<Self::Item>>(self, consumer: C) -> C::Result;
}

trait Callback<T> {
    type Output;
    fn call(self, item: T) -> Self::Output;
}

trait Indexed: Stream {
    fn with<C: Callback<Self::Item>>(self, callback: C) -> C::Output;
}

struct Collector<S>(PhantomData<S>);

impl<S> Collector<S> {
    fn new() -> Self {
        Self(PhantomData)
    }
}

impl<S: Default, T> Consumer<T> for Collector<S> {
    type Result = S;

    fn consume(self, _: T) -> S {
        S::default()
    }
}

impl<S: Default, T> Unindexed<T> for Collector<S> {}

trait Other {
    type Result;
}

impl<S> Other for Collector<S> {
    type Result = bool;
}

struct One<T>(T);

impl<T> Stream for One<T> {
    type Item = T;

    fn drive<C: Unindexed<T>>(self, consumer: C) -> C::Result {
        consumer.consume(self.0)
    }
}

impl<T> Indexed for One<T> {
    fn with<C: Callback<T>>(self, callback: C) -> C::Output {
        callback.call(self.0)
    }
}

fn collect<P: Stream, S: Default>(stream: P) -> S {
    stream.drive(Collector::new())
}

fn bridge<P: Indexed, C: Consumer<P::Item>>(stream: P, consumer: C) -> C::Result {
    struct Link<C>(C);
    impl<T, C: Consumer<T>> Callback<T> for Link<C> {
        type Output = C::Result;

        fn call(self, item: T) -> Self::Output {
            self.0.consume(item)
        }
    }
    stream.with(Link(consumer))
}

// Two bounds that reach one declaration name one owner.
fn drive_both<T, C: Consumer<T> + Unindexed<T>>(item: T, consumer: C) -> C::Result {
    consumer.consume(item)
}

trait Pick<A> {
    type Out;
    fn pick(self) -> Self::Out;
}

impl<T: Copy, A> Pick<A> for [T; 1] {
    type Out = T;

    fn pick(self) -> T {
        self[0]
    }
}

fn pick_first<C: Pick<u8>>(c: C) -> C::Out {
    c.pick()
}

fn main() {
    let got: u32 = collect(One(3u8));
    assert_eq!(got, 0);
    let forwarded: u16 = bridge(One(5u8), Collector::<u16>::new());
    assert_eq!(forwarded, 0);
    let both: u32 = drive_both(3u8, Collector::new());
    assert_eq!(both, 0);
    let wide: u64 = pick_first([4_000_000_000_000]);
    assert_eq!(wide, 4_000_000_000_000);
}
