// A reference to a fn item is `Fn` only with the bound's whole signature: `&fn(u8) -> bool` is no `Fn(&u8) -> bool`
fn is_x(c: u8) -> bool {
    c == b'x'
}
fn takes<F: Fn(&u8) -> bool>(f: F) -> bool {
    f(&b'x')
}
fn main() {
    println!("{}", takes(&is_x));
}
