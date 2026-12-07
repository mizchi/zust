fn invoke<F: FnOnce(&u8) -> bool>(f: F) -> bool {
    f(&2)
}

fn main() {
    let mut calls = 0u8;
    let mut pred = |value: &u8| {
        calls += 1;
        *value > 0
    };
    let reference = &mut pred;
    let accepted = invoke(&&reference);
    println!("{accepted}");
}
