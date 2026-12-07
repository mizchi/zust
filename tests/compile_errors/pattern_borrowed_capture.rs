fn invoke<T, F: FnOnce() -> Option<T>>(f: F) -> Option<T> {
    f()
}

fn dangling<'a>(_: &'a u8) -> Option<&'a u8> {
    let choice = Some(8);
    let value = invoke(|| match choice {
        Some(ref item) => Some(item),
        None => None,
    });
    value
}

fn main() {
    println!("{:?}", dangling(&0));
}
