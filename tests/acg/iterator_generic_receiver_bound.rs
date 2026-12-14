trait BitBlock {
    fn count_ones(self) -> usize;
}

impl BitBlock for u32 {
    fn count_ones(self) -> usize {
        self.count_ones() as usize + 7
    }
}

struct Blocks<B>(Option<B>);

impl<B> Iterator for Blocks<B> {
    type Item = B;

    fn next(&mut self) -> Option<B> {
        self.0.take()
    }
}

struct BitSet<B>(B);

impl<B: BitBlock + Copy> BitSet<B> {
    fn blocks(&self) -> Blocks<B> {
        Blocks(Some(self.0))
    }

    fn count(&self) -> usize {
        self.blocks().fold(0, |acc, n| acc + n.count_ones())
    }
}

fn typed<B: BitBlock>(block: B) -> usize {
    (|n: B| n.count_ones())(block)
}

struct ArrayBlocks<B>([B; 2]);

impl<B: BitBlock + Copy> ArrayBlocks<B> {
    fn count(&self) -> usize {
        self.0.iter().copied().fold(0, |acc, n| acc + n.count_ones())
    }
}

struct IteratorBlocks<I>(I);

impl<B: BitBlock, I: Iterator<Item = B>> IteratorBlocks<I> {
    fn count(self) -> usize {
        self.0.map(|n| n.count_ones()).sum::<usize>()
    }
}

fn main() {
    let bits = 0b1010u32;
    let bound = BitSet(bits).count();
    let inherent = Blocks(Some(bits)).fold(0u32, |acc, n| acc + n.count_ones());
    assert_eq!(bound, 9);
    assert_eq!(bound, typed(bits));
    assert_eq!(ArrayBlocks([bits, bits]).count(), 18);
    assert_eq!(IteratorBlocks(Blocks(Some(bits))).count(), 9);
    assert_eq!(inherent, 2);
    println!("{bound} {inherent}");
}
