#![allow(bindings_with_variant_name)]
#[derive(Clone, Copy)]
enum Color { Red, Blue }

trait Has { const A: u8; }
impl Has for () { const A: u8 = 3; }

fn local_owner() {
    enum E { A = 1 }
    use E::A as selected;
    fn choose<E: Has>() -> u8 { selected as u8 }
    fn generic<E>(value: E) -> E { value }
    println!("{} {}", choose::<()>(), generic(3u8));
}

fn main() {
    local_owner();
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
