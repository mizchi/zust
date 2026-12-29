struct Token<'a>(&'a str);
enum Splitter {
    Custom(fn(&str) -> Box<dyn Iterator<Item = Token<'_>> + '_>),
}
impl Splitter {
    fn words<'a>(&self, line: &'a str) -> Box<dyn Iterator<Item = Token<'a>> + 'a> {
        match self {
            Self::Custom(func) => func(line),
        }
    }
}
fn whole(input: &str) -> Box<dyn Iterator<Item = Token<'_>> + '_> {
    Box::new(std::iter::once(Token(input)))
}
fn main() {
    let split = Splitter::Custom(whole);
    let line = String::from("hello");
    for token in split.words(&line) {
        println!("{}", token.0);
    }
}
