use std::future::Future;

// A blanket extension trait for every future, with a default `map` (futures' FutureExt)
pub struct Mapped<Fut, F> {
    fut: Fut,
    f: F,
}

pub trait FutureExt: Future {
    fn map<U, F>(self, f: F) -> Mapped<Self, F>
    where
        F: FnOnce(Self::Output) -> U,
        Self: Sized,
    {
        Mapped { fut: self, f }
    }
}

impl<T: ?Sized> FutureExt for T where T: Future {}

fn total(v: Vec<u32>) -> u32 {
    v.iter().sum()
}

fn main() {
    // A boxed iterator's `map` is Iterator's, through std's `impl Iterator for Box<I>`
    let items: Box<dyn Iterator<Item = u32> + Send> = Box::new(vec![1, 2, 3].into_iter());
    let doubled = items.map(|x| x * 2).collect();
    println!("{}", total(doubled));

    let words: Box<dyn Iterator<Item = &str>> = Box::new("a bb ccc".split(' '));
    let lens: Vec<usize> = words.map(|w| w.len()).collect();
    println!("{:?}", lens);

    let ready = std::future::ready(5u8).map(|n| n + 1);
    let _ = (&ready.fut, &ready.f);
    println!("mapped");
}
