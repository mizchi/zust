// A trait object parameter that leaves out (or writes `'_` for) the trait's lifetime arguments takes an argument
// with lifetime arguments of its own (ttf-parser's colr.rs `paint_v0(.., painter: &mut dyn Painter, ..)`)
trait P<'a> { fn put(&mut self, s: &'a str); fn n(&self) -> usize; }
struct C<'a>(Vec<&'a str>);
impl<'a> P<'a> for C<'a> { fn put(&mut self, s: &'a str) { self.0.push(s) } fn n(&self) -> usize { self.0.len() } }
struct T<'a> { names: [&'a str; 2] }
impl<'a> T<'a> {
    fn go(&self, p: &mut dyn P<'a>) { self.v0(p); self.v1(p); println!("{}", self.v2(p)); }
    fn v0(&self, p: &mut dyn P) -> usize { p.n() }
    fn v2(&self, p: &mut dyn P<'_>) -> usize { p.n() + 1 }
    fn v1(&self, p: &mut dyn P<'a>) { for n in self.names { p.put(n) } }
}
fn main() { let t = T { names: ["a", "b"] }; let mut c = C(vec![]); t.go(&mut c); println!("{:?}", c.0); }
