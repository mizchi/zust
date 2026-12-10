use std::ops::Range;
struct G { s: u16, e: u16 }
impl G {
    fn range(&self) -> Range<usize> { (self.s as usize + 1)..(self.e as usize) }
    fn a(&self, xs: &[i32]) -> usize { xs[self.range()].len() }
    fn b(&self, xs: &[i32], p: impl Fn(&i32) -> bool) -> bool { let r = self.range(); xs[r].iter().any(p) }
    fn c<P: Fn(&i32) -> bool>(&self, xs: &[i32], p: P) -> bool { xs[self.range()].iter().any(p) }
}
fn main() {
    let g = G { s: 0, e: 3 };
    println!("{:?}", sums(&vec![1, 2, 3, 4], "héllo", &g));
    println!("{} {} {}", g.a(&[1, 2, 3, 4]), g.b(&[1, 2, 3, 4], |v| *v == 3), g.c(&[1, 2, 3, 4], |v| *v == 3));
}
fn sums(v: &Vec<u8>, s: &str, g: &G) -> (u32, usize) {
    (v[g.range()].iter().map(|&b| b as u32).sum(), s[g.range()].chars().count())
}
