trait Bound {}
impl Bound for u8 {}

trait Pick {
    fn pick(&self) -> u32 { 42 }
}
impl<T: Bound> Pick for &&T {}

trait Override {
    fn other(&self) -> u32 { 2 }
}
impl<T> Override for &&T {
    fn other(&self) -> u32 { 3 }
}

fn main() {
    let x = &&7u8;
    println!("{} {} {}", x.pick(), (&x).pick(), x.other());
}
