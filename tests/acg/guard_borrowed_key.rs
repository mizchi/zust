use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::BTreeSet;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key(u32);
impl Key {
    fn new(n: u32) -> Self {
        println!("key {}", n);
        Self(n)
    }
}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Task(Key, u32);
impl Borrow<Key> for Task {
    fn borrow(&self) -> &Key { &self.0 }
}
fn receiver(tasks: &RefCell<BTreeSet<Task>>) -> &RefCell<BTreeSet<Task>> {
    println!("receiver");
    tasks
}

fn main() {
    let tasks = RefCell::new(BTreeSet::new());
    tasks.borrow_mut().insert(Task(Key(1), 17));
    let key = Key(1);
    if let Some(t) = tasks.borrow_mut().get(&key) {
        println!("{}", t.1);
    }
    println!("{}", receiver(&tasks).borrow_mut().remove(&Key::new(1)));
    println!("{}", tasks.borrow().contains(&key));
}
