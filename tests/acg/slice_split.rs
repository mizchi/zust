use std::slice::Split;

fn is_zero(byte: &u8) -> bool {
    *byte == 0
}

fn split_named(bytes: &[u8]) -> Split<'_, u8, fn(&u8) -> bool> {
    bytes.split(is_zero as fn(&u8) -> bool)
}

fn split_opaque(bytes: &[u8]) -> impl DoubleEndedIterator<Item = &[u8]> {
    bytes.split(|byte| *byte == 0)
}

fn main() {
    let bytes = [0, 1, 0, 0, 2, 0];
    let mut parts = split_opaque(&bytes);
    println!("{:?}", parts.size_hint());
    println!("{:?} {:?}", parts.next(), parts.next_back());
    println!("{:?} {:?}", parts.next_back(), parts.next());
    println!(
        "{:?} {:?} {:?}",
        parts.next(),
        parts.next_back(),
        parts.next()
    );

    let mut empty = split_named(&[]);
    println!("{:?} {:?}", empty.next(), empty.next());
    let mut text = "keep:the:string".split(':');
    println!("{:?}", text.next());
}
