// A `RefCell<dyn Obs>` behind an Rc, a Box or a reference, coerced from a `RefCell<Sum>`: its borrows reach the object
// through the cell's unsized tail, a `&mut self` method through the RefMut's `deref_mut`. The cells made in the arms of
// an `if` or a `match`, or as the items of a `vec!`, are each coerced, and a loop's `i + 1` takes the method's u32. A
// `RefCell<[u32]>` from an array, whose literals take the slice's element type.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

trait Obs {
    fn notify(&mut self, v: u32);
    fn total(&self) -> u32;
}

struct Sum(u32);

impl Obs for Sum {
    fn notify(&mut self, v: u32) {
        self.0 += v;
    }
    fn total(&self) -> u32 {
        self.0
    }
}

struct Max(u32);

impl Obs for Max {
    fn notify(&mut self, v: u32) {
        self.0 = self.0.max(v);
    }
    fn total(&self) -> u32 {
        self.0
    }
}

struct Bus {
    subs: Vec<Rc<RefCell<dyn Obs>>>,
}

impl Bus {
    fn emit(&self, v: u32) {
        for s in &self.subs {
            s.borrow_mut().notify(v);
        }
    }
}

fn make(big: bool) -> Rc<RefCell<dyn Obs>> {
    if big { Rc::new(RefCell::new(Max(10))) } else { Rc::new(RefCell::new(Sum(1))) }
}

fn boxed(big: bool) -> Box<RefCell<dyn Obs>> {
    match big {
        true => Box::new(RefCell::new(Max(10))),
        false => Box::new(RefCell::new(Sum(1))),
    }
}

fn bump(c: &RefCell<dyn Obs>) {
    c.borrow_mut().notify(2);
}

struct W<T: ?Sized> {
    n: u32,
    t: T,
}

fn main() {
    let a = Rc::new(RefCell::new(Sum(0)));
    let b = Rc::new(RefCell::new(Max(0)));
    let bus = Bus { subs: vec![a.clone(), b.clone()] };
    bus.emit(3);
    bus.emit(7);
    println!("bus {} {}", a.borrow().0, b.borrow().total());

    let o: Rc<RefCell<dyn Obs>> = Rc::new(RefCell::new(Sum(0)));
    for i in 0..3 {
        o.borrow_mut().notify(i + 1);
    }
    println!("loop {}", o.borrow().total());

    let (x, y) = (make(true), make(false));
    x.borrow_mut().notify(20);
    y.borrow_mut().notify(20);
    println!("if {} {}", x.borrow().total(), y.borrow().total());

    let c = boxed(true);
    {
        let mut g = c.borrow_mut();
        g.notify(8);
        g.notify(25);
    }
    let free = c.try_borrow_mut().is_ok();
    let g = c.borrow();
    println!("match {} {} {}", g.total(), free, c.try_borrow_mut().is_err());
    drop(g);

    let cell = RefCell::new(Sum(1));
    bump(&cell);
    let r: &RefCell<dyn Obs> = &cell;
    println!("ref {} {}", r.borrow().total(), cell.borrow().0);

    let mut m: HashMap<&str, Rc<RefCell<dyn Obs>>> = HashMap::new();
    m.insert("s", Rc::new(RefCell::new(Sum(1))));
    m.insert("m", Rc::new(RefCell::new(Max(4))));
    m["s"].borrow_mut().notify(5);
    m.get("m").unwrap().borrow_mut().notify(9);
    let mut k: Vec<String> = m.iter().map(|(k, v)| format!("{}={}", k, v.borrow().total())).collect();
    k.sort();
    println!("map {:?}", k);

    let s: Rc<RefCell<dyn Obs>> = Rc::new(RefCell::new(Sum(2)));
    let w: Weak<RefCell<dyn Obs>> = Rc::downgrade(&s);
    if let Some(u) = w.upgrade() {
        u.borrow_mut().notify(3);
    }
    println!("weak {} {}", s.borrow().total(), Rc::strong_count(&s));
    drop(s);
    println!("gone {}", w.upgrade().is_none());

    let s = Rc::new(RefCell::new(Sum(3)));
    let shared: Rc<RefCell<dyn Obs>> = s.clone();
    shared.borrow_mut().notify(4);
    println!("shared {} {}", shared.borrow().total(), s.borrow().0);

    let p: Rc<W<dyn Obs>> = Rc::new(W { n: 2, t: Sum(6) });
    println!("tail {} {}", p.n, p.t.total());

    let words: Rc<RefCell<[u32]>> = Rc::new(RefCell::new([1, 2, 3]));
    words.borrow_mut()[0] += 5;
    let sum: u32 = words.borrow().iter().sum();
    println!("slice {} {}", sum, words.borrow().len());
}
