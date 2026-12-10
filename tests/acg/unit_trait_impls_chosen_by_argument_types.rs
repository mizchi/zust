// Several impls of one trait for `()`: outside a generic fn the call's arguments choose the impl, as in rustc
trait Tr<T> {
    fn m(&self, x: T) -> u32;
}

impl Tr<u8> for () {
    fn m(&self, x: u8) -> u32 {
        x as u32 + 100
    }
}

impl Tr<u16> for () {
    fn m(&self, x: u16) -> u32 {
        x as u32 + 200
    }
}

fn main() {
    println!("{} {}", ().m(1u8), ().m(2u16));
    let a: u8 = 3;
    let b: u16 = 4;
    println!("{} {}", ().m(a), ().m(b));
}
