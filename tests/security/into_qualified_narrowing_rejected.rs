//! `<u16 as Into<u8>>::into(x)`: std has no `From<u16> for u8`, so the call is E0277, not the truncating cast a
//! number's `into` would make.
//@ rule: trait bounds (a generic fn's bounds hold of the types it is called with)
//@ expect: reject
fn main() {
    let a = <u16 as Into<u8>>::into(300u16); //~ ERROR E0277
    println!("{}", a);
}
