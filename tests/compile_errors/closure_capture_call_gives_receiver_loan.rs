// A closure whose `&mut` capture is the receiver of a call whose value goes nowhere, but whose signature names the
// receiver's region in an argument's type (`fn register<'a>(&'a self, c: &RefCell<Option<&'a str>>)`): the cell the
// closure returns holds the capture's loan, so a mutable use of the capture after it conflicts, as rustc
use std::cell::RefCell;
pub struct G { path: String }
impl G { fn register<'a>(&'a self, c: &RefCell<Option<&'a str>>) { *c.borrow_mut() = Some(&self.path); } }
fn f(this: &mut G, o: Option<RefCell<Option<&str>>>) -> usize {
    let v = o.unwrap_or_else(|| { let cell = RefCell::new(None); this.register(&cell); cell });
    this.path.push('y');
    v.borrow().map(|s| s.len()).unwrap_or(0)
}
fn main() { let mut g = G { path: "p".into() }; println!("{}", f(&mut g, None)); }
