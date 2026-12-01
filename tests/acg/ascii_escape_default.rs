// `core::ascii::escape_default(b)` / `std::ascii::escape_default(b)`: the bytes of a byte's escape (aho-corasick's
// DebugByte, which capitalizes the hex digits)
fn show(b: u8) -> String {
    let mut bytes = [0u8; 10];
    let mut len = 0;
    for (i, mut c) in core::ascii::escape_default(b).enumerate() {
        if i >= 2 && b'a' <= c && c <= b'f' {
            c -= 32;
        }
        bytes[len] = c;
        len += 1;
    }
    String::from_utf8(bytes[..len].to_vec()).unwrap()
}
fn main() {
    for b in [b'a', b'\n', b'\t', b'\'', b'"', b'\\', 0u8, 0x7f, 0xab, b' '] {
        print!("{} ", show(b));
    }
    println!();
    println!("{} {}", std::ascii::escape_default(b'\r'), std::ascii::escape_default(0x1f).count());
}
