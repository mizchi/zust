// The impl an integer literal argument picks among one trait's impls for one type (#347's review): the impl's other
// parameters must take the other arguments too, `M::make(0, true)` is `impl<T> Make<T, bool>`'s, not
// `Make<u32, u8>`'s, whose first parameter alone takes the literal
trait Make<A, B> {
    fn make(a: A, b: B) -> u32;
}
struct M;
impl<T> Make<T, bool> for M {
    fn make(_: T, _: bool) -> u32 {
        1
    }
}
impl Make<u32, u8> for M {
    fn make(_: u32, _: u8) -> u32 {
        2
    }
}

fn main() {
    println!("{}", M::make(0, true));
    println!("{}", M::make(0, 5u8));
    println!("{}", M::make(0, 5));
}
