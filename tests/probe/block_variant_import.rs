#![allow(bindings_with_variant_name)]
#[derive(Clone, Copy)]
enum Color { Red, Blue }

fn main() {
    let blue = Color::Blue;
    {
        use Color::Red;
        println!("{}", match blue { Red => 1, _ => 2 });
    }
    println!("{}", match blue { Red => 3 });
    {
        use Color::*;
        println!("{}", match blue { Red => 4, Blue => 5 });
    }
}
