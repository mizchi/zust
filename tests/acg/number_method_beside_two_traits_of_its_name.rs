// A number's own method beside two traits' of its name that the program implements for it: the number's, as
// rustc's probe takes an inherent method first (bit-vec's `self.count_ones() as usize` in its `impl BitBlock for
// u32`, beside num-traits' PrimInt)
trait Block: Copy {
    fn count_ones(self) -> usize;
}
impl Block for u32 {
    fn count_ones(self) -> usize {
        self.count_ones() as usize * 10
    }
}
trait Other {
    fn count_ones(self) -> u32;
}
impl Other for u32 {
    fn count_ones(self) -> u32 {
        <u32>::count_ones(self) + 100
    }
}
fn main() {
    println!("{} {} {}", 3u32.count_ones(), Block::count_ones(3u32), Other::count_ones(3u32));
}
