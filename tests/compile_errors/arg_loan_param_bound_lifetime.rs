// A type parameter bounded by a lifetime the result names (`S: Into<&'a str>` of `-> &'a str`): the result may hold
// what the argument borrows, and the local it borrows goes away while the result is returned (E0515), as rustc
pub struct M { v: Vec<i32> }
impl M {
    pub fn conv<'a, S: Into<&'a str>>(&mut self, s: S) -> &'a str { let _ = &self.v; s.into() }
}
fn g<'b>(m: &mut M) -> &'b str { let r = String::from("a"); let s: &str = &r; let o = m.conv(s); o }
fn main() { let mut m = M { v: vec![] }; println!("{}", g(&mut m)); }
