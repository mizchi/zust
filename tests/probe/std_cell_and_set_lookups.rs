// std items dioxus-core uses: `BTreeSet::get` by a borrowed key, `From<T>` for `RefCell` / `Cell`,
// `Ref::filter_map` / `RefMut::filter_map` and `std::any::type_name_of_val`
use std::borrow::Borrow;
use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::{BTreeSet, VecDeque};

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Order(u32);

struct Task {
    order: Order,
    queue: RefCell<VecDeque<usize>>,
}

impl Borrow<Order> for Task {
    fn borrow(&self) -> &Order {
        &self.order
    }
}

impl PartialEq for Task {
    fn eq(&self, o: &Self) -> bool {
        self.order == o.order
    }
}

impl Eq for Task {}

impl PartialOrd for Task {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Task {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.order.cmp(&o.order)
    }
}

impl From<Order> for Task {
    fn from(order: Order) -> Self {
        Task { order, queue: VecDeque::new().into() }
    }
}

fn main() {
    let mut set = BTreeSet::new();
    set.insert(Task::from(Order(3)));
    set.insert(Task::from(Order(1)));
    set.insert(Task::from(Order(8)));
    if let Some(t) = set.get(&Order(3)) {
        t.queue.borrow_mut().push_back(7);
    }
    println!("{:?} {} {:?}", set.get(&Order(3)).map(|t| t.queue.borrow().len()), set.get(&Order(2)).is_none(), set.get(&Order(8)).map(|t| &t.order));
    let words: BTreeSet<String> = ["b", "a"].iter().map(|s| s.to_string()).collect();
    println!("{:?} {:?}", words.get("a"), words.get("z"));

    let n: Cell<u8> = 4.into();
    n.set(n.get() + 1);
    let r: RefCell<Vec<u8>> = vec![1u8].into();
    r.borrow_mut().push(2);
    println!("{} {:?}", n.get(), r.borrow());

    let cells = RefCell::new(vec![Some(5u8), None]);
    let first = Ref::filter_map(cells.borrow(), |v| v.get(0).and_then(|f| f.as_ref())).ok().unwrap();
    println!("{}", *first);
    drop(first);
    let missing = Ref::filter_map(cells.borrow(), |v| v.get(1).and_then(|f| f.as_ref()));
    let back = missing.err().map(|guard| guard.len());
    let mut m = RefMut::filter_map(cells.borrow_mut(), |v| v.get_mut(0).and_then(|f| f.as_mut())).ok().unwrap();
    *m += 1;
    drop(m);
    let none = RefMut::filter_map(cells.borrow_mut(), |v| v.get_mut(1).and_then(|f| f.as_mut())).is_err();
    println!("{:?} {none} {:?}", back, cells.borrow());

    println!("{} {}", std::any::type_name_of_val(&5u32), std::any::type_name_of_val("x"));
}
