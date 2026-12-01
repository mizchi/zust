fn apply(f: Box<dyn Fn::(u8) -> u8>) -> u8 { f(4) }
fn twice<F: FnMut::(u8) -> u8>(mut f: F, arg: u8) -> u8 {
    let first = f(arg);
    f(first)
}
fn consume<F: FnOnce::() -> u8>(f: F) -> u8 { f() }
fn main() {
    println!("{} {} {}", apply(Box::new(|n| n + 1)), twice(|n| n + 2, 3), consume(|| 8));
}
