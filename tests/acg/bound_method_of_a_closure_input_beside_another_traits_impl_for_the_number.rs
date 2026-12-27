// A closure's input that is a type parameter's value, the item of an iterator the generic body writes with it: its
// bound's method, where the instance's type is a number with a method of the name of its own and an impl of another
// trait's (bit-set's `blocks().fold(0, |acc, n| acc + n.count_ones())` of `B: BitBlock`, beside num-traits' PrimInt)
mod num {
    pub trait PrimInt: Copy {
        fn count_ones(self) -> u32;
    }
    impl PrimInt for u32 {
        fn count_ones(self) -> u32 {
            <u32>::count_ones(self)
        }
    }
}
mod vec {
    pub trait Block: Copy {
        fn count_ones(self) -> usize;
    }
    impl Block for u32 {
        fn count_ones(self) -> usize {
            self.count_ones() as usize * 10
        }
    }
    pub struct BitVec<B = u32> {
        pub storage: Vec<B>,
    }
    pub struct Blocks<'a, B: 'a> {
        iter: std::slice::Iter<'a, B>,
    }
    impl<B: Block> Iterator for Blocks<'_, B> {
        type Item = B;
        fn next(&mut self) -> Option<B> {
            self.iter.next().cloned()
        }
    }
    impl<B: Block> BitVec<B> {
        pub fn blocks(&self) -> Blocks<'_, B> {
            Blocks { iter: self.storage.iter() }
        }
    }
}
mod set {
    use crate::vec::{BitVec, Block};
    pub struct Set<B: Block = u32> {
        pub bit_vec: BitVec<B>,
    }
    impl<B: Block> Set<B> {
        // (the item of a struct's own iterator, Blocks<'_, B>)
        pub fn count(&self) -> usize {
            self.bit_vec.blocks().fold(0, |acc, n| acc + n.count_ones())
        }
        // (the item of a Vec's, `iter().copied()` of a Vec<B>)
        pub fn total(&self) -> usize {
            self.bit_vec.storage.iter().copied().map(|n| n.count_ones()).sum()
        }
    }
}
fn main() {
    let s: set::Set = set::Set { bit_vec: vec::BitVec { storage: vec![3u32, 7] } };
    println!("{} {} {}", s.count(), s.total(), num::PrimInt::count_ones(7u32));
}
