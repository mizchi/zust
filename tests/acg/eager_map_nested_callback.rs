use std::cell::{Cell, RefCell};
struct Inner {
    val: i32,
}
impl Inner {
    fn step(&mut self, index: usize) -> Option<i32> {
        Some(index as i32)
    }
    fn group_key(&mut self, index: usize) -> i32 {
        self.val + index as i32
    }
}
struct Parent<F> {
    _f: F,
    index: Cell<usize>,
    inner: RefCell<Inner>,
}
struct Group<'a, F> {
    parent: &'a Parent<F>,
    index: usize,
    first: Option<i32>,
}
struct Groups<'a, F> {
    parent: &'a Parent<F>,
}
impl<'a, F> Iterator for Groups<'a, F> {
    type Item = (i32, Group<'a, F>);
    fn next(&mut self) -> Option<Self::Item> {
        let index = self.parent.index.get();
        self.parent.index.set(index + 1);
        let inner = &mut *self.parent.inner.borrow_mut();
        inner.step(index).map(|elt| {
            let key = inner.group_key(index);
            (
                key,
                Group {
                    parent: self.parent,
                    index,
                    first: Some(elt),
                },
            )
        })
    }
}
fn main() {
    let parent = Parent {
        _f: || {},
        index: Cell::new(3),
        inner: RefCell::new(Inner { val: 1 }),
    };
    let mut g = Groups { parent: &parent };
    let (k, v) = g.next().unwrap();
    println!(
        "{} {} {} {}",
        k,
        v.parent.index.get(),
        v.index,
        v.first.unwrap()
    );
}
