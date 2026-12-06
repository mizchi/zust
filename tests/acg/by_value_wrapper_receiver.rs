use std::pin::Pin;

trait A {
    fn one(self) -> u32;
}

impl A for Pin<&mut u32> {
    fn one(self) -> u32 {
        *self + 1
    }
}

fn main() {
    let mut n = 41;
    println!("{}", Pin::new(&mut n).one());
}
