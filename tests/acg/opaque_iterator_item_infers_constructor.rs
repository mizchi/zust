struct Make<T> { remaining: usize, tag: std::marker::PhantomData<T> }
impl<T> Make<T> {
    fn new(remaining: usize) -> Self { Self { remaining, tag: std::marker::PhantomData } }
}
impl<T: Default> Iterator for Make<T> {
    type Item = Result<T, u8>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 { return None; }
        self.remaining -= 1;
        Some(Ok(T::default()))
    }
}
fn stream(size: Option<usize>) -> Option<impl Iterator<Item = Result<i16, u8>>> {
    size.map(Make::new)
}
fn main() {
    let mut values = stream(Some(2)).unwrap();
    println!("{:?} {:?} {:?}", values.next(), values.next(), values.next());
}
