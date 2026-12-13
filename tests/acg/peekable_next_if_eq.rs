struct Word(&'static str);

impl PartialEq<str> for Word {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

fn first_nonzero<I: Iterator<Item = u8>>(iter: I) -> Option<u8> {
    let mut bytes = iter.peekable();
    while bytes.next_if_eq(&0).is_some() {}
    bytes.next()
}

fn main() {
    let mut bytes = [0u8, 3].into_iter().peekable();
    assert_eq!(bytes.next_if_eq(&0), Some(0));
    assert_eq!(bytes.next(), Some(3));
    assert_eq!(first_nonzero([0u8, 0, 3].into_iter()), Some(3));

    let mut braces = "{}".chars().peekable();
    assert!(braces.next_if_eq(&'}').is_none());
    assert_eq!(braces.next_if_eq(&'{'), Some('{'));
    assert_eq!(braces.next(), Some('}'));
    assert_eq!(braces.next_if_eq(&'}'), None);

    let mut words = std::iter::once(Word("match")).peekable();
    assert!(words.next_if_eq("different").is_none());
    println!("{}", words.next_if_eq("match").unwrap().0);
    assert!(words.next_if_eq("match").is_none());
}
