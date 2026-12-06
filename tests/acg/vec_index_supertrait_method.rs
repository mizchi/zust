use std::ops::Index;

trait Select: Index<usize> {
    fn select(&self) -> Option<&Self::Output> {
        Some(&self[0])
    }
}

impl<T> Select for [T] {}

trait IteratorSelect: Iterator + Sized {
    fn select(mut self) -> Option<Self::Item> {
        self.next()
    }
}

impl<I: Iterator> IteratorSelect for I {}

trait Reset {
    fn reset(&mut self);
}

impl Reset for [u16] {
    fn reset(&mut self) {
        self[0] = 0;
    }
}

trait SampleBorrow<T> {
    fn read(self) -> T;
}

impl SampleBorrow<usize> for usize {
    fn read(self) -> usize {
        self
    }
}

trait Sampler {
    type Output;
    fn limit<B: SampleBorrow<Self::Output>>(low: B) -> Self::Output;
}

struct SampleUsize;
impl Sampler for SampleUsize {
    type Output = usize;
    fn limit<B: SampleBorrow<Self::Output>>(low: B) -> Self::Output {
        low.read()
    }
}

fn main() {
    let mut values = vec![900u16];
    println!("{:?}", values.select());
    values.reset();
    println!("{:?}", values.select());
    println!("{:?}", [42u8].into_iter().select());
    println!("{}", SampleUsize::limit(7));
}
