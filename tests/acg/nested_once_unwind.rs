struct Token(u32);
impl Drop for Token {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn call<F: FnOnce()>(f: F) {
    f()
}
fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let x = Token(3);
    let f = Box::new(Box::new(move || {
        drop(x);
        panic!("stop");
    }));
    let r = std::panic::catch_unwind(|| call(f));
    println!("{}", r.is_err());
}
