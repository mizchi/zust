fn class(kind: &bool) -> impl Iterator<Item = (u8, u8)> {
    let slice: &[(u8, u8)] = if *kind { &[(b'A', b'Z')] } else { &[(b'a', b'z')] };
    slice.iter().copied()
}

fn class_chars(kind: &bool) -> impl Iterator<Item = (char, char)> {
    class(kind).map(|(start, end)| (char::from(start), char::from(end)))
}

fn main() { println!("{:?}", class_chars(&true).next()); }
