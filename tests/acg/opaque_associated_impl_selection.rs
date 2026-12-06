use std::marker::PhantomData;

struct Values<Mode, T> {
    left: usize,
    types: PhantomData<(Mode, T)>,
}

fn make<T>(left: usize) -> Values<u16, T> {
    Values { left, types: PhantomData }
}

impl<T> Iterator for Values<u8, T> {
    type Item = T;
    fn next(&mut self) -> Option<T> { None }
}

impl<T: Default> Iterator for Values<u16, T> {
    type Item = Result<T, u8>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.left == 0 { return None; }
        self.left -= 1;
        Some(Ok(T::default()))
    }
}

trait Pick<Mode> { type Item; }
impl<T> Pick<u8> for Values<u16, T> { type Item = bool; }
impl<T> Pick<u16> for Values<u16, T> { type Item = T; }

fn stream(n: Option<usize>) -> Option<impl Iterator<Item = Result<i16, u8>>> {
    n.map(make)
}

fn select(n: Option<usize>) -> Option<impl Pick<u16, Item = i16>> {
    n.map(make)
}

fn main() {
    let mut stream = stream(Some(1)).unwrap();
    println!("{:?} {}", stream.next(), select(Some(1)).is_some());
}
