fn invoke<T>(f: Box<dyn FnOnce() -> T>) -> T {
    f()
}
fn main() {
    let value = String::from("cast");
    let view = &value as &str;
    println!("{} {}", view, &invoke(Box::new(|| String::from("temporary"))) as &str);
}
