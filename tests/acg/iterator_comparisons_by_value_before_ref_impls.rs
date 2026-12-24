// A by-value receiver of a type that is an Iterator: Iterator's eq / ne / cmp take `self`, at the method probe's
// first step, before the `&self` methods of the type's own PartialEq / Ord impls (typed-path's components)
use std::cmp::Ordering;

struct Digits<'a> {
    rest: &'a [u8],
}

impl<'a> Digits<'a> {
    fn new(rest: &'a [u8]) -> Self {
        Digits { rest }
    }
}

impl<'a> Iterator for Digits<'a> {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        let (&first, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(first)
    }
}

impl PartialEq for Digits<'_> {
    fn eq(&self, other: &Self) -> bool {
        let a = Self::new(self.rest);
        let b = Self::new(other.rest);
        a.eq(b)
    }
}

impl Eq for Digits<'_> {}

impl PartialOrd for Digits<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Digits<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        let a = Self::new(self.rest);
        let b = Self::new(other.rest);
        a.cmp(b)
    }
}

fn main() {
    let x = Digits::new(b"123");
    let y = Digits::new(b"123");
    let z = Digits::new(b"124");
    println!("{} {} {:?} {:?}", x == y, x == z, Ord::cmp(&x, &z), PartialOrd::partial_cmp(&z, &x));
    println!("{} {} {}", x < z, x != z, x.rest.len());
    println!("{} {}", Digits::new(b"98").ne(Digits::new(b"98")), Digits::new(b"9").eq(Digits::new(b"90")));
    println!("{:?}", Digits::new(b"2").cmp(Digits::new(b"10")));
}
