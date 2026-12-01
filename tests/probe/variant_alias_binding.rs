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
#[deny(bindings_with_variant_name)]
mod generic {
    use super::Color;
    #[allow(bindings_with_variant_name)]
    pub(super) fn bound<T, U>(c: Color) -> u8 where T: Copy, U: Copy {
        match c {
            Green if { let ok; ok = true; ok } => {
                let result;
                result = match Green { Color::red => 1u8, Color::Green => 2 };
                result
            }
            _ => 0,
        }
    }
    macro_rules! define_allowed {
        () => { #[allow(bindings_with_variant_name)] pub(super) fn generated(c: Color) -> u8 { match c { Green => 7, _ => 0 } } };
    }
    define_allowed!();
}
fn inherited(c: Color) -> u8 {
    fn nested(c: Color) -> u8 { match c { Green => 7, _ => 0 } }
    nested(c)
}
fn main() {
    println!("{}", inherited(Color::red));
    println!("{}", generic::bound::<u8, u16>(Color::Green));
    println!("{}", generic::generated(Color::red));
    use Color::red as selected;
    println!("{} {} {}", imported(Color::Green), bound(Color::red), stringify!(selected));
    match Color::red { Green => println!("{:?}", Green), _ => {} }
    println!("{}", matches!(Color::Green, selected));
}
