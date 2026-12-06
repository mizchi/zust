fn parse(src: &[u8]) -> u16 {
    let high = unsafe { *src.get_unchecked(0) };
    let low = unsafe { *src.get_unchecked(1) };
    u16::from(high >> 6) | (u16::from(low & 0xC0) << 2)
}

fn main() {
    let mut data = [0xC0u8, 0, 9];
    let range = 1..3;
    let tail = unsafe { data.get_unchecked_mut(range) };
    *unsafe { tail.get_unchecked_mut(0) } = 0xC0;
    let window = unsafe { data.get_unchecked(..2) };
    println!("{} {}", parse(window), data[2]);
}
