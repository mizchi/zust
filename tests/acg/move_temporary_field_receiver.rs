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

struct Empty;

impl Drop for Empty {
    fn drop(&mut self) {
        println!("drop empty");
    }
}

impl Empty {
    fn consume(self) {
        println!("consume empty");
    }
}

struct Inner(Empty);
struct Outer(Inner);
struct Siblings {
    first: Empty,
    second: Empty,
    data: u8,
}

fn nested() -> Outer {
    Outer(Inner(Empty))
}

fn siblings() -> Siblings {
    Siblings { first: Empty, second: Empty, data: 0 }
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

    let zero = nested().0.0;
    println!("bound empty");
    drop(zero);

    siblings().first.consume();
    println!("after consuming sibling");
}
