#![allow(bindings_with_variant_name)]
enum E { A, B }
#[deny(bindings_with_variant_name)]
fn outer(e: E) -> u8 {
    fn inner(e: E) -> u8 { match e { A => 1, _ => 0 } }
    inner(e)
}
fn main() { outer(E::B); }
