fn main() {
    let mut chars = '🦀'.escape_unicode();
    println!("{:?} {}", chars, chars);
    chars.next();
    println!("{:?} {}", chars, chars);
    println!("{:#?}", '\n'.escape_unicode());
    println!("{:?} {:?}", '\u{7f}'.escape_debug(), 'é'.escape_default());
    let mut literal = 'a'.escape_debug();
    literal.next();
    println!("{:?}", literal);
    let mut escaped = 'a'.escape_default();
    escaped.next();
    println!("{:?}", escaped);
}
