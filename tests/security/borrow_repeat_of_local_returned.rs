//! `&[x; 2]` of a local x is a temporary of the function (only a repeat of constants is promoted to static data):
//! returning it is E0515, as `&[x, x]` is
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
fn pair(x: u8) -> &'static [u8; 2] {
    &[x; 2] //~ ERROR E0515
}

fn main() {
    println!("{:?}", pair(3));
}
