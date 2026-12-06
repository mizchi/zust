use std::str::EncodeUtf16;
fn utf16(text: &str) -> EncodeUtf16<'_> {
    text.encode_utf16()
}
fn main() {
    let text = String::from("Axé水😀\0\u{10ffff}");
    let mut units = text[1..].encode_utf16();
    println!("{:?} {:?}", units.size_hint(), units.next());
    println!("{:?}", units.clone().collect::<Vec<u16>>());
    println!("{:?} {:?} {:?}", utf16("").next(), utf16("a").next(), utf16("a"));
    let mut pair = "😀".encode_utf16();
    println!("{:?} {:?} {:?} {:?}", pair.next(), pair.size_hint(), pair.next(), pair.next());
}
