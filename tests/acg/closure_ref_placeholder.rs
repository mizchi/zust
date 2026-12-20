fn reg<F: Fn(&u8)>(f: F) {
    f(&3);
}
fn store(v: &u8) {
    println!("{}", v);
}
fn main() {
    let action = move |act: &_| store(act);
    reg(action);
}
