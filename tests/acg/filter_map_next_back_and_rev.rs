// FilterMap from the back: next_back and rev (bindgen's `self.parse_callbacks.iter().filter_map(|cb| f(cb.as_ref())).next_back()`)
use std::rc::Rc;
trait Cb { fn name(&self) -> Option<String>; }
struct A(u8);
impl Cb for A { fn name(&self) -> Option<String> { (self.0 % 2 == 1).then(|| format!("a{}", self.0)) } }
fn last<T>(cbs: &[Rc<dyn Cb>], f: impl Fn(&dyn Cb) -> Option<T>) -> Option<T> {
    cbs.iter().filter_map(|cb| f(cb.as_ref())).next_back()
}
fn main() {
    let cbs: Vec<Rc<dyn Cb>> = vec![Rc::new(A(1)), Rc::new(A(3)), Rc::new(A(4))];
    println!("{:?}", last(&cbs, |c| c.name()));
    let v = [1, 2, 3, 4, 5, 6];
    let r: Vec<i32> = v.iter().filter_map(|&x| (x % 2 == 0).then_some(x * 10)).rev().collect();
    let mut it = v.iter().filter_map(|&x| (x > 2).then_some(x));
    println!("{:?} {:?} {:?} {:?}", r, it.next_back(), it.next(), it.next_back());
}
