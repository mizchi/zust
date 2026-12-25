use std::ops::{Index, IndexMut};

fn main() {
    let mut v = vec![1u8, 2, 3];
    IndexMut::index_mut(&mut v, 1usize..).reverse();
    println!("{:?}", v);
    *IndexMut::index_mut(&mut v, 0usize) = 5;
    println!(
        "{} {:?}",
        Index::index(&v, 0usize),
        std::ops::Index::index(&v, 1usize..)
    );
}
