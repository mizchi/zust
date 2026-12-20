// Indexing a type with its own `Index` / `IndexMut` through a RefCell's guard (dioxus-core's `RefCell<Slab<T>>`):
// `(*g)[i]`, the target's impls
use std::cell::RefCell;
use std::ops;

struct Slab<T> {
    v: Vec<T>,
}

impl<T> ops::Index<usize> for Slab<T> {
    type Output = T;
    fn index(&self, i: usize) -> &T {
        &self.v[i]
    }
}

impl<T> ops::IndexMut<usize> for Slab<T> {
    fn index_mut(&mut self, i: usize) -> &mut T {
        &mut self.v[i]
    }
}

struct Node {
    parent: Option<u8>,
    children: Vec<usize>,
}

fn main() {
    let c = RefCell::new(Slab { v: vec![Node { parent: Some(3), children: vec![4, 5] }, Node { parent: None, children: vec![] }] });
    let m = c.borrow();
    println!("{:?} {} {}", m[0].parent, m[0].children[1], m[1].children.len());
    drop(m);
    let mut w = c.borrow_mut();
    w[1].parent = Some(9);
    w[0].children.push(6);
    drop(w);
    c.borrow_mut()[0].parent = None;
    let r = c.borrow();
    println!("{:?} {:?} {:?}", r[0].parent, r[1].parent, r[0].children);
}
