trait Label {
    fn label(&self) -> u32;
}

struct Token;

impl Label for Token {
    fn label(&self) -> u32 { 1 }
}

impl<T: Label + ?Sized> Label for &T {
    fn label(&self) -> u32 { (**self).label() + 10 }
}

trait Parser {
    type Output;
    fn parse(self) -> Self::Output;
}

impl<F: FnOnce() -> T, T> Parser for F {
    type Output = T;
    fn parse(self) -> T { self() }
}

fn parser<T: Copy>(value: T) -> impl Parser<Output = (T, T)> {
    move || (value, value)
}

fn prepare(token: &Token) -> (&Token, bool) {
    (token, true)
}

fn main() {
    let token = Token;
    let (wrapped, flag) = prepare(&token);
    assert!(flag);
    println!("{} {}", wrapped.label(), (&&*wrapped).label());
    let (a, b) = parser(2u32).parse();
    println!("{a} {b}");
}
