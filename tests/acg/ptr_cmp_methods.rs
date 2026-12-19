// Comparison methods of std's pointers (Box, Rc, Arc), which compare by their targets: `a.max(b)` / `min` / `clamp`
// of two Boxes or Rcs gives one of the pointers back (the second of two equal ones for max, the first for min), and
// `eq` / `ne` / `lt` / `ge` take a reference to another pointer. And std::cmp's functions of values that are not
// Copy (Strings, Vecs, Rcs, types with a Drop), with max_by / min_by and their _by_key forms
use std::cmp::Ordering;
use std::rc::Rc;
use std::sync::Arc;

struct D(&'static str, i32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
impl PartialEq for D {
    fn eq(&self, o: &D) -> bool {
        self.1 == o.1
    }
}
impl Eq for D {}
impl PartialOrd for D {
    fn partial_cmp(&self, o: &D) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for D {
    fn cmp(&self, o: &D) -> Ordering {
        self.1.cmp(&o.1)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
struct K(i32);

fn main() {
    let a = Box::new(7);
    let b: Box<i32> = a.max(Box::new(3));
    let c = Rc::new(4).min(Rc::new(9)).clamp(Rc::new(5), Rc::new(8));
    let d = Arc::new(K(2)).max(Arc::new(K(1)));
    println!("{} {} {:?}", b, c, d);
    let x = Rc::new(5);
    println!("{} {} {} {}", x.eq(&Rc::new(5)), x.ne(&Rc::new(6)), x.lt(&Rc::new(6)), x.ge(&Rc::new(6)));
    let y = Box::new(K(3));
    println!("{} {}", y.le(&Box::new(K(3))), Box::new(2.5).gt(&Box::new(1.0)));
    println!("{}", Box::new(2.5f64).clamp(1.0, 2.0));

    let m = Box::new(D("e", 5)).max(Box::new(D("f", 5)));
    println!("box max {}", m.0);
    let n = Rc::new(D("g", 1)).min(Rc::new(D("h", 1)));
    println!("rc min {} {}", n.0, Rc::strong_count(&n));

    let r = std::cmp::max(D("a", 1), D("b", 1));
    println!("max {}", r.0);
    let r2 = std::cmp::min(D("c", 1), D("d", 1));
    println!("min {}", r2.0);
    let s = std::cmp::max(String::from("x"), String::from("yy"));
    let v = std::cmp::min(Vec::from([3, 1]), Vec::from([2]));
    let w = core::cmp::max(Rc::new(1), Rc::new(2));
    println!("{} {:?} {}", s, v, w);
    let k1 = std::cmp::min_by_key(Vec::from([1, 2, 3]), Vec::from([9, 8, 7]), |v| v.len());
    let k2 = std::cmp::max_by_key(Vec::from([1, 2, 3]), Vec::from([9, 8, 7]), |v| v.len());
    let k3 = std::cmp::max_by(K(1), K(1), |a, b| a.cmp(b));
    let k4 = std::cmp::min_by(String::from("b"), String::from("a"), |a, b| a.cmp(b));
    println!("{:?} {:?} {:?} {}", k1, k2, k3, k4);
}
