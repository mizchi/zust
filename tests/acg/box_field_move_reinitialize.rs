struct Token(u32);
impl Drop for Token {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
struct Arg {
    ty: Box<Token>,
    extra: Token,
}
fn main() {
    let mut c = Arg {
        ty: Box::new(Token(7)),
        extra: Token(100),
    };
    let transform = |mut item: Token| {
        item.0 += 1;
        item
    };
    for _ in 0..2 {
        *c.ty = transform(*c.ty);
    }
    *c.ty = Token(10);
    let c = c;
    println!("value {}", c.ty.0);
}
