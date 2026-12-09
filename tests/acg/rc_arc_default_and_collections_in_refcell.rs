// `Rc<T>` / `Arc<T>` made by `Default::default()`: a new box holding T's default, not a zero-filled pointer that a
// clone or a read goes through (#1338; futures' `LocalPool::new()` makes its queue this way). And the collections whose
// default is their empty value inside a `RefCell` / `Cell` (`Rc<RefCell<VecDeque<_>>>`), which did not meet the
// impl's `T: Default`
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Default)]
struct Pool {
    queue: Rc<RefCell<VecDeque<u32>>>,
    names: Arc<String>,
}

#[derive(Default)]
struct Sets {
    a: RefCell<HashSet<u32>>,
    b: RefCell<BTreeMap<u32, u32>>,
    c: RefCell<BTreeSet<u32>>,
    d: Cell<u64>,
}

fn main() {
    let s: Rc<u32> = Default::default();
    let t = s.clone();
    println!("{} {}", t, Rc::strong_count(&s));

    let a: Arc<u32> = Default::default();
    let b = a.clone();
    println!("{} {}", b, Arc::strong_count(&a));

    let p = Pool::default();
    let q = p.clone();
    q.queue.borrow_mut().push_back(3);
    p.queue.borrow_mut().push_back(4);
    println!("{:?} {} {:?}", p.queue.borrow(), Rc::strong_count(&p.queue), q.names);

    let r: Rc<Vec<u8>> = Rc::default();
    let w = Rc::<String>::default();
    let none: Option<Rc<i64>> = None;
    println!("{:?} {:?} {}", r, w, none.unwrap_or_default());

    let x = Sets::default();
    x.a.borrow_mut().insert(1);
    x.b.borrow_mut().insert(2, 3);
    x.c.borrow_mut().insert(4);
    x.d.set(x.d.get() + 5);
    println!("{:?} {:?} {:?} {}", x.a.borrow(), x.b.borrow(), x.c.borrow(), x.d.get());
}
