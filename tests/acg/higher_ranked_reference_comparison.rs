struct Key(bool);

impl PartialEq<Key> for &str {
    fn eq(&self, other: &Key) -> bool {
        self.len() == 4 && other.0
    }
}

struct Text(&'static str);

impl<T> PartialEq<T> for Text
where
    for<'a> &'a str: PartialEq<T>,
{
    fn eq(&self, other: &T) -> bool {
        self.0 == *other
    }
}

fn compare<T>(text: &str, other: &T) -> bool
where
    for<'a> &'a str: PartialEq<T>,
{
    text == *other
}

fn main() {
    println!("{}", Text("four") == Key(true));
    println!("{}", Text("four") != Key(true));
    println!("{}", compare("four", &Key(true)));
    println!("{}", compare("three", &Key(true)));
}
