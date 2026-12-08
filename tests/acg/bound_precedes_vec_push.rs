enum Token {
    Number(u8),
}

trait Container: Sized {
    fn create() -> Self;
    fn push(&mut self, value: Token);
}

impl Container for Vec<u8> {
    fn create() -> Self {
        Vec::new()
    }

    fn push(&mut self, value: Token) {
        let Token::Number(value) = value;
        self.push(value);
    }
}

fn parse<C: Container>(byte: u8) -> C {
    let mut value = C::create();
    value.push(Token::Number(byte));
    value
}

fn main() {
    println!("{}", parse::<Vec<u8>>(19)[0]);
}
