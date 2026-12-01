#![allow(non_camel_case_types, bindings_with_variant_name, unreachable_patterns)]
#[derive(Debug)]
enum Color { red, Green }

fn imported(c: Color) -> u8 {
    use Color::{red as selected};
    match c { selected => 1, _ => 2 }
}
fn bound(c: Color) -> u8 {
    match c { selected => match selected { Color::red => 3, Color::Green => 4 } }
}
fn main() {
    use Color::red as selected;
    println!("{} {} {}", imported(Color::Green), bound(Color::red), stringify!(selected));
    match Color::red { Green => println!("{:?}", Green), _ => {} }
    println!("{}", matches!(Color::Green, selected));
}
