struct Token(&'static str);

impl Drop for Token {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

impl Token {
    fn consume(self, count: usize) {
        println!("consume {} {count}", self.0);
    }
}

struct Parts {
    sibling: Token,
    result: Result<Token, ()>,
    token: Token,
}

fn create() -> Parts {
    Parts {
        sibling: Token("sibling"),
        result: Ok(Token("result")),
        token: Token("token"),
    }
}

fn early_return(leave: bool) {
    create().token.consume(if leave { return } else { 42 });
}

fn main() {
    let value = create().result.unwrap();
    println!("got {}", value.0);
    drop(value);

    let value = create().token;
    println!("got {}", value.0);
    drop(value);

    early_return(true);
    early_return(false);
}
