// The impl an integer literal argument picks among one trait's impls for one type (#347's review): a suffixed literal
// (`1f32`, `2u32`) is of its own type, not `{integer}`
trait Make<A> {
    fn make(a: A) -> u32;
}
struct M;
impl Make<f32> for M {
    fn make(a: f32) -> u32 {
        a as u32 + 100
    }
}
impl Make<u32> for M {
    fn make(a: u32) -> u32 {
        a
    }
}

fn main() {
    println!("{}", M::make(1f32));
    println!("{}", M::make(1));
    println!("{}", M::make(2u32));
}
