trait Count {
    fn count_bytes(self, suffix: usize) -> usize
    where
        Self: Sized,
    {
        self.size() + suffix
    }

    fn size(&self) -> usize;
}

impl Count for &[u8] {
    fn size(&self) -> usize {
        self.len()
    }
}

impl Count for &[u8; 2] {
    fn size(&self) -> usize {
        10
    }
}

trait Marker {}
impl Marker for &[u8; 4] {}

trait Competing {
    fn count_bytes(self, suffix: usize) -> usize;
}

impl<T: Marker> Competing for T {
    fn count_bytes(self, suffix: usize) -> usize {
        suffix
    }
}

fn main() {
    assert_eq!(b"abc".count_bytes(2), 5);
    assert_eq!(b"ab".count_bytes(2), 12);
    let array = b"abcd";
    assert_eq!(array.count_bytes(12), 12);
}
