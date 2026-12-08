use std::str::EscapeDefault;

fn escapes(text: &str) -> EscapeDefault<'_> {
    text.escape_default()
}

fn main() {
    let input = String::from("a\n\\'\"é😀\0");
    let mut escape = input.escape_default();
    println!("{}", escape.next().unwrap());
    println!("{}", escape.clone());
    println!("{}", escape.collect::<String>());
    let mut empty = escapes("");
    assert_eq!(empty.next(), None);
    assert_eq!(empty.next(), None);
}
