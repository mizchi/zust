trait Tokenize {}
impl Tokenize for u8 {}
impl<T: Tokenize + ?Sized> Tokenize for &T {}
impl<T: Tokenize + ?Sized> Tokenize for Box<T> {}

trait Repeat {
    fn next(&self) -> Option<&Self> {
        Some(self)
    }
}
impl<T: Tokenize + ?Sized> Repeat for T {}

trait Labeled: Tokenize {
    fn label(&self) -> &str;
}
impl Labeled for u8 {
    fn label(&self) -> &str {
        "token"
    }
}

fn check_token(_: &impl Tokenize) -> &str {
    "forwarded"
}

fn check_object(token: &dyn Labeled) {
    println!("{} {}", token.label(), check_token(&token));
}

fn items() -> Box<dyn Iterator<Item = u32>> {
    Box::new([1, 2, 3].into_iter())
}

fn main() {
    println!("{}", items().any(|item| item == 2));
    check_object(&7u8);
    println!("{}", *7u8.next().unwrap());
}
