struct Word(&'static str);

impl PartialEq<str> for Word {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

fn main() {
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
