type ChannelIndex = u64;

mod storage {
    pub type Word = u16;
}

type Word = storage::Word;
type ChannelWord = Word;

fn channel_bytes(words: &[ChannelWord]) -> impl Iterator<Item = [u8; 2]> + Clone + '_ {
    type LocalWord = ChannelWord;
    words.iter().copied().map(LocalWord::to_be_bytes)
}

trait SignedPower {
    fn checked_next_power_of_two(self) -> u8;
}

impl SignedPower for i32 {
    fn checked_next_power_of_two(self) -> u8 { 7 }
}

fn main() {
    println!("{:?} {:?} {:?}", 5usize.checked_next_power_of_two(), 200u8.checked_next_power_of_two(), 0u32.checked_next_power_of_two());
    println!("{:?} {:?} {:?}", 128u8.checked_next_power_of_two(), 129u8.checked_next_power_of_two(), u64::MAX.checked_next_power_of_two());
    println!("{:?} {:?}", (1u128 << 127).checked_next_power_of_two(), ((1u128 << 127) + 1).checked_next_power_of_two());
    println!("{} {}", 5usize.next_power_of_two(), 64u8.next_power_of_two());
    let a: Option<usize> = Some(5);
    println!("{:?}", a.and_then(usize::checked_next_power_of_two));
    println!("{:?}", Some(3u8).and_then(u8::checked_next_power_of_two).unwrap_or(0) + 1);
    println!("{:?} {:?}", Some(5u64).and_then(ChannelIndex::checked_next_power_of_two),
        Some(u64::MAX).and_then(ChannelIndex::checked_next_power_of_two));
    println!("{} {}", 3i32.checked_next_power_of_two(), i32::checked_next_power_of_two(3));
    println!("{:?}", channel_bytes(&[258]).next());
}
