trait Seed {
    fn seed() -> u32;
}
trait AddSeed {
    fn add(value: u32) -> u32;
}
impl<T: Seed> AddSeed for T {
    fn add(value: u32) -> u32 { T::seed() + value }
}

struct Number;
impl Seed for Number {
    fn seed() -> u32 { 8 }
}

fn main() {
    println!("{} {}", Number::add(3), <Number as AddSeed>::add(7));
}
