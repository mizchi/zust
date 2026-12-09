// A closure whose value is made of its `&mut` capture (`this.s()` returned): the result of `unwrap_or_else` holds
// the capture's loan, so a mutable use of the capture after it while the result is used conflicts (E0502), as rustc
pub struct G { path: String }
impl G { fn s(&self) -> &str { &self.path } }
fn f(this: &mut G, o: Option<&str>) -> usize {
    let v = o.unwrap_or_else(|| { if this.s().is_empty() { "" } else { this.s() } });
    this.path.push('y');
    v.len()
}
fn main() { let mut a = G { path: "p".into() }; println!("{}", f(&mut a, None)); }
