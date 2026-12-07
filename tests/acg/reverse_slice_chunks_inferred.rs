use std::ops::{Deref, DerefMut};

struct Items([u16; 5]);

impl Deref for Items {
    type Target = [u16];
    fn deref(&self) -> &Self::Target { &self.0 }
}

impl DerefMut for Items {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}

fn main() {
    let mut values = [1u16, 2, 3, 4, 5];
    let mut chunks = values.rchunks(2);
    let mut exact = values.rchunks_exact(2);
    println!("{:?} {:?}", chunks.next(), exact.next_back());
    values.rchunks_mut(2).next().unwrap()[0] = 40;
    values.rchunks_exact_mut(2).next_back().unwrap()[0] = 20;
    println!("{values:?}");

    let mut nums = Items([1, 2, 3, 4, 5]);
    nums.rchunks_mut(2).next().unwrap()[0] = 40;
    nums.rchunks_exact_mut(2).next_back().unwrap()[0] = 20;
    println!("{:?}", nums.0);
}
