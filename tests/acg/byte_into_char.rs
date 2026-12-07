enum Escape {
    Byte(u8),
    Unicode(char),
}

fn unescape(value: Escape) -> char {
    match value {
        Escape::Byte(byte) => byte.into(),
        Escape::Unicode(ch) => ch,
    }
}

fn main() {
    let high: char = 0xffu8.into();
    println!("{} {} {}", unescape(Escape::Byte(b'A')), unescape(Escape::Unicode('雪')), high);
}
