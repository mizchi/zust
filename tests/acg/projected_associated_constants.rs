trait Number {
    const WIDTH: u32;
}

struct Word<const N: usize>;

impl<const N: usize> Number for Word<N> {
    const WIDTH: u32 = N as u32;
}

trait WithSize {
    type Width: Number;
    fn width(&self) -> u32;
}

struct Counter;

impl WithSize for Counter {
    type Width = Word<17>;
    fn width(&self) -> u32 { Self::Width::WIDTH }
}

fn generic_width<T: WithSize>(_: &T) -> u32 {
    T::Width::WIDTH
}

fn main() {
    let counter = Counter;
    println!("{} {}", counter.width(), generic_width(&counter));
}
