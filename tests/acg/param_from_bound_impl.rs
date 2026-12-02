// A type parameter that only another one's bound names (`fn check<'r, I, T: Itble<'r, usize, I>>(cont: &T)`): the
// trait's arguments of its one impl for the type the call gives that parameter, as rustc selects the goal's only
// candidate.
use std::ops::Range;

trait Itble<'r, T, I: Iterator<Item = T>> {
    fn iter(&'r self) -> I;
}

impl<'r> Itble<'r, usize, Range<usize>> for (usize, usize) {
    fn iter(&'r self) -> Range<usize> {
        let &(min, max) = self;
        min..max
    }
}

fn check<'r, I: Iterator<Item = usize>, T: Itble<'r, usize, I>>(cont: &'r T) -> usize {
    cont.iter().sum()
}

trait Pick<X> {
    fn pick(&self) -> X;
}
impl Pick<u8> for String {
    fn pick(&self) -> u8 {
        self.len() as u8
    }
}
fn picked<X, T: Pick<X>>(t: &T) -> X {
    t.pick()
}

fn main() {
    let pair = (3usize, 6usize);
    let s = String::from("four");
    let p = picked(&s);
    println!("{} {}", check(&pair), p);
}
