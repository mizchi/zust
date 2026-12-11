use std::ops::{Deref, Range};

trait ReadAt<'a> {
    fn read_at(self, range: Range<u64>) -> &'a [u8];
}

impl<'a> ReadAt<'a> for &'a [u8] {
    fn read_at(self, range: Range<u64>) -> &'a [u8] {
        &self[range.start as usize..range.end as usize]
    }
}

#[derive(Clone, Copy)]
struct Data<T>(T);

impl<T> Deref for Data<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

fn read<'a, R: ReadAt<'a> + Copy>(data: Data<R>, end: u64) -> &'a [u8] {
    data.read_at(1..end)
}

fn main() {
    assert_eq!(read(Data(&[7u8, 42][..]), 2), &[42]);
}
