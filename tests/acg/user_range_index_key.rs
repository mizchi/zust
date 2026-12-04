use std::ops::{Index, IndexMut, Range};

struct Key(usize);
struct Values([u8; 2]);

impl Index<Range<Key>> for Values {
    type Output = u8;

    fn index(&self, range: Range<Key>) -> &u8 {
        &self.0[range.start.0]
    }
}

impl IndexMut<Range<Key>> for Values {
    fn index_mut(&mut self, range: Range<Key>) -> &mut u8 {
        &mut self.0[range.end.0]
    }
}

fn main() {
    let mut values = Values([5, 8]);
    let first: &u8 = &values[Key(0)..Key(1)];
    assert_eq!(*first, 5);
    let second: &mut u8 = &mut values[Key(0)..Key(1)];
    *second = 13;
    assert_eq!(values.0, [5, 13]);
}
