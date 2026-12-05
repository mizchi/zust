struct Cycle<T>(T);
impl<T> Cycle<T> {
    const VALUE: u64 = Self::VALUE;
}
fn main() {
    println!("{}", Cycle::<u8>::VALUE);
}
