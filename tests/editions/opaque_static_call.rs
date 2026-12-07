// A call of a fn whose `impl Iterator` result captures no lifetime (before edition 2024: its bounds name none) holds
// no borrow of the argument: the iterator over a `&'static` slice is 'static, and another such result may return it
// (regex-syntax's `ascii_class_as_chars`). From edition 2024 both results capture `k`, which they may.
enum Kind { Digit, Upper }

fn table(k: &Kind) -> impl Iterator<Item = (u8, u8)> {
    let s: &'static [(u8, u8)] = match *k {
        Kind::Digit => &[(b'0', b'9')],
        Kind::Upper => &[(b'A', b'Z')],
    };
    s.iter().copied()
}

fn chars(k: &Kind) -> impl Iterator<Item = (char, char)> {
    table(k).map(|(s, e)| (char::from(s), char::from(e)))
}

fn main() {
    for (s, e) in chars(&Kind::Digit).chain(chars(&Kind::Upper)) {
        println!("{s}-{e}");
    }
}
