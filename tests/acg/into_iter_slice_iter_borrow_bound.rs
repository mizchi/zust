// A slice's `iter()` given to a fn of an `I: IntoIterator<Item = P>` (iterated by a `for` loop), and `p.borrow()` of
// its items by the bound `P: core::borrow::Borrow<Properties>` written as a path, with no `use` of the trait
// (regex-syntax's `Properties::union(hirs.iter().map(..))`)
#[derive(Debug, Clone, Copy)]
struct Properties(u32);
impl Properties {
    fn union<I, P>(props: I) -> u32
    where
        I: IntoIterator<Item = P>,
        P: core::borrow::Borrow<Properties>,
    {
        let mut s = 0;
        for p in props {
            s = s * 10 + p.borrow().0;
        }
        s
    }
}
fn run(v: &[Properties]) -> u32 {
    Properties::union(v.iter())
}
fn main() {
    let w = vec![Properties(1), Properties(2)];
    println!("{} {} {}", run(&w), Properties::union(w.iter()), Properties::union(vec![Properties(7)]));
}
