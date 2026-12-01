// `Result<Option<T>, E>::transpose` and back, `RangeInclusive::start()` / `end()`, `Enumerate::next_back`, an isize's
// try_into (regex-automata)
use std::convert::TryInto;
fn find(n: i32) -> Result<Option<u8>, String> {
    if n < 0 { Err("neg".into()) } else if n == 0 { Ok(None) } else { Ok(Some(n as u8)) }
}
struct Countdown(u8);
impl Iterator for Countdown {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        self.0 = self.0.checked_sub(1)?;
        Some(self.0)
    }
}
impl DoubleEndedIterator for Countdown {
    fn next_back(&mut self) -> Option<u8> { self.next() }
}
impl ExactSizeIterator for Countdown {
    fn len(&self) -> usize { self.0 as usize }
}
fn main() {
    let mut countdown = Countdown(3).enumerate().rev();
    println!("{:?}", countdown.next());
    let a: Option<Result<u8, String>> = find(3).transpose();
    let b = find(0).transpose();
    let c = find(-1).transpose();
    println!("{:?} {:?} {:?}", a, b, c);
    let r = b'a'..=b'z';
    println!("{} {}", r.start (), r.end ());
    let flags = [true, false, true, false];
    let last = flags.iter().enumerate().rev().find(|(_, f)| **f).map(|(i, _)| i);
    let mut it = flags.iter().enumerate();
    println!("{:?} {:?}", last, it.next_back());
    let d: isize = -3;
    let u: Result<usize, _> = d.try_into();
    let v: usize = (5isize).try_into().unwrap();
    println!("{} {}", u.is_err(), v);
}
