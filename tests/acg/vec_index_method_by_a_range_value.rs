// `v.index(r)` / `v.index_mut(r)` of a Vec with `r` a Range value, not a literal (pest's Stack:
// `self.cache.index(range)`): std's Index by the range, a slice.
use std::ops::{Index, IndexMut, Range, RangeFrom};

struct Stack<T> {
    cache: Vec<T>,
}

impl<T: Clone> Index<Range<usize>> for Stack<T> {
    type Output = [T];

    fn index(&self, range: Range<usize>) -> &[T] {
        self.cache.index(range)
    }
}

fn tail(v: &mut Vec<u8>, from: RangeFrom<usize>) -> &mut [u8] {
    v.index_mut(from)
}

fn main() {
    let s = Stack { cache: vec![1, 2, 3, 4] };
    println!("{:?} {:?}", &s[1..3], s.index(0..1));
    let v = vec![5, 6, 7];
    let r = 1..3;
    println!("{:?} {}", v.index(r), v.index(2));
    let mut w = vec![1u8, 2, 3];
    tail(&mut w, 1..).reverse();
    println!("{:?}", w);
}
