// Several impls of one trait for `()`: in a generic fn with no `(): Tr<..>` bound the call's arguments still choose
// the impl, as in rustc (issue #1651)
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

fn generic<T>(_: T) -> u32 {
    ().m(1u8) + ().m(2u16)
}

struct W<T>(T);

impl<T> W<T> {
    fn sum(&self) -> u32 {
        ().m(3u8) + ().m(4u16)
    }
}

fn main() {
    println!("{}", generic("x"));
    println!("{}", W(0i64).sum());
}
