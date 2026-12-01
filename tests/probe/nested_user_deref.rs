use std::ops::{Deref, DerefMut};

struct StackVec { data: [u64; 4], len: usize }

impl Deref for StackVec {
    type Target = [u64];
    fn deref(&self) -> &[u64] { &self.data[..self.len] }
}

impl DerefMut for StackVec {
    fn deref_mut(&mut self) -> &mut [u64] { &mut self.data[..self.len] }
}

fn bit_length(x: &[u64]) -> usize { x.len() * 64 }
fn change(x: &mut [u64]) { x[0] = 9; }

impl StackVec {
    fn deref(&self) -> &[u64] { &self.data[..1] }
    fn bits(&self) -> usize { bit_length(&self) }
}

fn main() {
    let mut v = StackVec { data: [1; 4], len: 3 };
    println!("{} {}", v.bits(), bit_length(&&&v));
    change(&mut &mut v);
    println!("{}", v.data[0]);
}
