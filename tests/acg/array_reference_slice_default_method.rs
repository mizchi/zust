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

fn main() {
    assert_eq!(b"abc".count_bytes(2), 5);
    assert_eq!(b"ab".count_bytes(2), 12);
}
