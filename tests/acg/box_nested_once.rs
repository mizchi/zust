struct Token(u32);
impl Drop for Token {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn call<F: FnOnce() -> Token>(f: F) -> Token {
    f()
}
fn boxed<F: FnOnce() -> Token>(f: Box<Box<F>>) -> Token {
    f()
}
fn main() {
    let x = Token(1);
    let f = Box::new(Box::new(move || x));
    println!("{}", call(f).0);
    let y = Token(2);
    let f = Box::new(Box::new(Box::new(move || y)));
    println!("{}", call(f).0);
    let z = Token(3);
    println!("{}", boxed(Box::new(Box::new(move || z))).0);
}
