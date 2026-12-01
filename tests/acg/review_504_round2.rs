// #504 review, round 2: `&base()[range()]` evaluates the base before the range
use std::ops::Range;
static DATA: [i32; 5] = [1, 2, 3, 4, 5];
struct S { v: Vec<i32>, s: String }
fn base(log: &mut Vec<&'static str>) -> &'static [i32] { log.push("base"); &DATA }
fn range(log: &mut Vec<&'static str>) -> Range<usize> { log.push("range"); 1..3 }
impl S {
    fn get(&mut self) -> &mut Vec<i32> { self.s.push('b'); &mut self.v }
    fn span(&mut self) -> Range<usize> { self.s.push('r'); 0..2 }
}
fn mark(n: &std::cell::Cell<i32>, d: i32, r: Range<usize>) -> Range<usize> { n.set(n.get() * 10 + d); r }
fn main() {
    let mut log = vec![];
    let a = &base(&mut log)[range(&mut log)];
    println!("{:?} {:?}", a, log);
    let mut s = S { v: vec![5, 6, 7], s: String::new() };
    let r = s.span();
    let w = &mut s.v[r];
    w[0] = 9;
    let v = vec![10, 20, 30];
    let x = &v[0..2];
    let y = &v[s.span()];
    println!("{:?} {:?} {:?} {}", s.v, x, y, s.s);
    let n = std::cell::Cell::new(0);
    let z = &mut s.get()[mark(&n, 1, 0..2)];
    z[1] = 0;
    let t = &v[mark(&n, 2, 1..2)];
    println!("{:?} {:?} {} {}", s.v, t, s.s, n.get());
}
