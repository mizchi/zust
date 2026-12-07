trait Output {
    type Item: Send + Sync;
    fn read(self) -> Self::Item;
}

struct Wrapped<I>(I);

impl<I: Iterator<Item: Send + Sync>> Output for Wrapped<I> {
    type Item = I::Item;

    fn read(mut self) -> Self::Item {
        self.0.next().unwrap()
    }
}

fn main() {
    println!("{}", Wrapped([23u32].into_iter()).read());
}
