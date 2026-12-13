const fn digit(byte: u8) -> u8 {
    let byte = byte.to_ascii_lowercase();
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => panic!("invalid hex digit"),
    }
}

const fn parse<const N: usize>(hex: &str) -> [u64; N] {
    let hex = hex.as_bytes();
    let mut words = [0; N];
    let digits_per_word = core::mem::size_of::<u64>() * 2;
    let mut i = 0;
    while i < hex.len() {
        let value = digit(hex[hex.len() - 1 - i]);
        words[i / digits_per_word] |= (value as u64) << ((i % digits_per_word) * 4);
        i += 1;
    }
    words
}

static WORDS: [u64; 2] = parse("1aBCdef0123456789");

fn main() {
    assert_eq!(WORDS, [0xabcdef0123456789, 1]);
}
