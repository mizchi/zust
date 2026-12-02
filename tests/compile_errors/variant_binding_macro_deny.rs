#![allow(bindings_with_variant_name)]
enum E { A, B }
macro_rules! make {
    () => { #[deny(bindings_with_variant_name)] fn f(e: E) -> u8 { match e { A => 1, _ => 2 } } };
}
make!();
fn main(){ println!("{}",f(E::B)); }
