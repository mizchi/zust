trait SampleBorrow<T> {
    fn borrow(&self) -> &T;
}

impl<T> SampleBorrow<T> for T {
    fn borrow(&self) -> &T {
        self
    }
}

impl<T> SampleBorrow<T> for &T {
    fn borrow(&self) -> &T {
        *self
    }
}

fn limits<T: Copy, Low: SampleBorrow<T>, High: SampleBorrow<T>>(low: Low, high: High) -> (T, T) {
    (*low.borrow(), *high.borrow())
}

fn main() {
    const LOW: u32 = 7;
    let (low, high) = limits(LOW, 16);
    println!("{low} {high}");
}
