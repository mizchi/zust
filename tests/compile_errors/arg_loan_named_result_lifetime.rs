// The result names the argument's lifetime (`-> &'x str` of `k: &'x str`): it holds the argument's loan, and the
// local it borrows goes away while the result is returned (E0515), as rustc
pub struct M { v: Vec<i32> }
impl M {
    pub fn pick<'x>(&mut self, k: &'x str) -> &'x str { let _ = &self.v; k }
}
fn f(m: &mut M) -> &str { let r = String::from("a"); let s: &str = &r; let o = m.pick(s); o }
fn main() { let mut m = M { v: vec![] }; println!("{}", f(&mut m)); }
