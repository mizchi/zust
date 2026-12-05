use core::ops::Bound::{self, Excluded, Included};
use std::ops::{Index, IndexMut};

struct Rows(Vec<u32>);

trait KeyIndex {
    fn as_index(&self) -> usize;
}
impl KeyIndex for u32 {
    fn as_index(&self) -> usize {
        *self as usize
    }
}
impl<Q: KeyIndex + ?Sized> Index<&Q> for Rows {
    type Output = u32;
    fn index(&self, index: &Q) -> &Self::Output {
        &self.0[index.as_index()]
    }
}

impl Index<(Bound<usize>, Bound<usize>)> for Rows {
    type Output = [u32];
    fn index(&self, index: (Bound<usize>, Bound<usize>)) -> &Self::Output {
        &self.0[index]
    }
}

impl IndexMut<(Bound<usize>, Bound<usize>)> for Rows {
    fn index_mut(&mut self, index: (Bound<usize>, Bound<usize>)) -> &mut Self::Output {
        &mut self.0[index]
    }
}

fn main() {
    let mut rows = Rows(vec![8, 9, 10]);
    println!("{:?}", &rows[(Included(1), Excluded(3))]);
    let bounds = (Included(0), Excluded(2));
    let values = &mut rows[bounds];
    values[1] = 14;
    println!("{} {:?}", rows[&1u32], &rows.0);
}
