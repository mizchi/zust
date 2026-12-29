struct Bytes<const N: usize>([u8; N]);
struct Pair(Bytes<{ &2 }>);

fn main() {}
