trait IteratorPrefix: Iterator {
    fn strip_prefix<Prefix>(&mut self, prefix: Prefix) -> bool
    where
        Prefix: IntoIterator<Item = Self::Item>,
        Self::Item: PartialEq,
    {
        for item in prefix {
            if self.next() != Some(item) {
                return false;
            }
        }
        true
    }
}

impl<I: Iterator> IteratorPrefix for I {}

fn tag(input: &str) -> Option<&str> {
    match input.trim() {
        value if value.starts_with("enumeration") => {
            let value = value.strip_prefix("enumeration").unwrap().trim();
            Some(value)
        }
        _ => None,
    }
}

fn main() {
    println!("{:?} {:?}", tag(" enumeration  Entry "), tag("string"));
    let mut numbers = 2..5;
    println!("{} {:?}", numbers.strip_prefix([2, 3]), numbers.next());
}
