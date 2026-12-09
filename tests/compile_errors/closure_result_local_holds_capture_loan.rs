// A closure whose value is a local of its body assigned from its `&mut` capture (`x = this.s(); x`): the result of
// `unwrap_or_else` holds the capture's loan, so a mutable use of the capture after it while the result is used
// conflicts (E0502), as rustc
pub struct G { path: String }
impl G { fn s(&self) -> &str { &self.path } }
fn g(this: &mut G, o: Option<&str>) -> usize {
    let v = o.unwrap_or_else(|| { let mut x = ""; x = this.s(); x });
    this.path.push('y');
    v.len()
}
fn main() { let mut a = G { path: "p".into() }; println!("{}", g(&mut a, None)); }
