// An inherent associated function before a trait impl's of the same name for an integer literal argument (#347's
// review): `S::f(0)` is the inherent `f<T>`, as rustc resolves the path, though only the trait's takes an integer;
// `Ipv4Addr::from(0)`'s choice of the one `From` impl taking an integer is among trait impls only
trait Tr {
    fn f(_: u32) -> u32;
}
struct S;
impl S {
    fn f<T>(_: T) -> u32 {
        1
    }
}
impl Tr for S {
    fn f(_: u32) -> u32 {
        2
    }
}

// (a trait with different arguments for one type, and no inherent fn: the impl that takes an integer)
trait Make<A> {
    fn make(a: A) -> u32;
}
struct M;
impl Make<[u8; 2]> for M {
    fn make(a: [u8; 2]) -> u32 {
        a[0] as u32 + a[1] as u32
    }
}
impl Make<u16> for M {
    fn make(a: u16) -> u32 {
        a as u32 * 10
    }
}

fn main() {
    println!("{}", S::f(0));
    println!("{}", <S as Tr>::f(0));
    println!("{}", S::f("x"));
    println!("{}", M::make(4));
    println!("{}", M::make([1, 2]));
}
