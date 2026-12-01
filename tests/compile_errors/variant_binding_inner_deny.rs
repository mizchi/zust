#![allow(bindings_with_variant_name, unreachable_patterns)]
enum Color { Red, Green }
#[deny(bindings_with_variant_name)]
fn red<T, U>(c: Color) -> u8 {
    match c { Red => 1, _ => 2 }
}
fn main() { println!("{}", red::<u8, u16>(Color::Green)); }
